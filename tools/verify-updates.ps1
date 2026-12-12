param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Collections.Generic;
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
 [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")] static extern IntPtr GetControlText(IntPtr window,uint message,IntPtr wp,StringBuilder text);
 [DllImport("user32.dll")] static extern bool RegisterHotKey(IntPtr window,int id,uint modifiers,uint key);
 [DllImport("user32.dll")] static extern bool UnregisterHotKey(IntPtr window,int id);
 static readonly HashSet<int> ownedHotkeys=new HashSet<int>();
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 public static IntPtr Find(uint wanted,string value) { IntPtr found=IntPtr.Zero; EnumWindows((window,p)=> { uint process; GetWindowThreadProcessId(window,out process); var text=new StringBuilder(256); GetClassNameW(window,text,256); if(process==wanted&&text.ToString()==value){found=window;return false;}return true;},IntPtr.Zero); return found; }
 public static string Text(IntPtr window) { var text=new StringBuilder(65536);GetWindowTextW(window,text,text.Capacity);return text.ToString(); }
 public static bool Checked(IntPtr parent,int id) { return SendMessageW(GetDlgItem(parent,id),0xf0,IntPtr.Zero,IntPtr.Zero).ToInt32()==1; }
 public static void Click(IntPtr parent,int id) { using(var permit=InputPermit(false)){InputGuard();if(!PostMessageW(GetDlgItem(parent,id),0xf5,IntPtr.Zero,IntPtr.Zero))throw new InvalidOperationException("Test control is unavailable");} }
 public static void Close(IntPtr window) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(window,0x10,IntPtr.Zero,IntPtr.Zero);} }
 public static void SettingsChanged(IntPtr window) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(window,0x8003,IntPtr.Zero,IntPtr.Zero);} }
 public static void Tab(IntPtr parent,int index) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(GetDlgItem(parent,30),0x1330,new IntPtr(index),IntPtr.Zero);} }
 public static int HotkeyMask(IntPtr tray) { return SendMessageW(tray,0x8008,IntPtr.Zero,IntPtr.Zero).ToInt32(); }
 public static string ControlText(IntPtr parent,int id) { var text=new StringBuilder(4096);GetControlText(GetDlgItem(parent,id),0x0d,new IntPtr(text.Capacity),text);return text.ToString(); }
 public static bool Reserve(int id,uint modifiers,uint key) { using(var permit=InputPermit(false)){InputGuard();bool registered=RegisterHotKey(IntPtr.Zero,id,modifiers,key);if(registered)ownedHotkeys.Add(id);return registered;} }
 public static void Release(int id) { using(var permit=InputPermit(true)){if(ownedHotkeys.Remove(id))UnregisterHotKey(IntPtr.Zero,id);} }
 public static void SetBinding(IntPtr parent,int id,int packed) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(GetDlgItem(parent,id),0x401,new IntPtr(packed),IntPtr.Zero);} }
 public static void Dismiss(IntPtr dialog) { using(var permit=InputPermit(false)){InputGuard();int id=GetDlgItem(dialog,1)!=IntPtr.Zero?1:2;IntPtr button=GetDlgItem(dialog,id);if(button==IntPtr.Zero||!IsWindowEnabled(button)||!PostMessageW(dialog,0x111,new IntPtr(id),button))throw new InvalidOperationException("Test error dialog is unavailable");} }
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
function Close-UpdateDialog([IntPtr]$Dialog) {
    Wait-UpdateCondition { [UpdatesProbe]::IsWindowVisible($Dialog) -and [UpdatesProbe]::IsWindowEnabled($Dialog) } 'error dialog ready'
    # MB_OK uses either IDOK or IDCANCEL for its only button on Windows.
    [UpdatesProbe]::Dismiss($Dialog)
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
function Set-UpdatePreference([bool]$Enabled) {
    $taskSession.RequireActive()
    $taskSaved = [IO.File]::ReadAllText($taskConfigFile) | ConvertFrom-Json
    $taskSaved.auto_update = $Enabled
    [IO.File]::WriteAllText($taskConfigFile,($taskSaved | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
}
function New-PendingFixture([string]$Suffix,[string]$Candidate = $taskTarget) {
    $taskSession.RequireActive()
    $taskFixtureStage = Join-Path $taskOutput ('.FastShot-update-' + $Suffix)
    [void][IO.Directory]::CreateDirectory($taskFixtureStage)
    Copy-Item -LiteralPath $Candidate -Destination (Join-Path $taskFixtureStage 'next.exe')
    $taskFixtureHash = (Get-FileHash -LiteralPath $Candidate -Algorithm SHA256).Hash.ToLowerInvariant()
    $taskFixtureRelease = @{tag_name='v99.0.0';body='FastShot verified cache fixture';draft=$false;prerelease=$false;assets=@(
        @{name='FastShot.exe';size=(Get-Item -LiteralPath $Candidate).Length;digest=('sha256:'+$taskFixtureHash);browser_download_url='https://github.com/spl33t/FastShot/releases/download/v99.0.0/FastShot.exe'}
        @{name='SHA256SUMS.txt';size=100;browser_download_url='https://github.com/spl33t/FastShot/releases/download/v99.0.0/SHA256SUMS.txt'}
    )}
    $taskFixture = @{target=$taskTarget;directory=$taskFixtureStage;sha256=$taskFixtureHash;release=$taskFixtureRelease}
    [IO.File]::WriteAllText((Join-Path $taskFixtureStage 'stage.json'),(@{target=$taskTarget;pending_file=$taskPendingFile} | ConvertTo-Json),[Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText($taskPendingFile,($taskFixture | ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false))
    return $taskFixtureStage
}
function Find-UpdatedProcess {
    $taskSession.RequireActive()
    return Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.ExecutablePath -eq $taskTarget -and $_.CommandLine -match '--cleanup-update|--update-trial' } | Select-Object -First 1
}
function New-CrashFixture {
    $taskSession.RequireActive()
    $taskCrashPath = Join-Path $taskOutput 'FastShot-crash-fixture.exe'
    $taskCompiler = New-Object Microsoft.CSharp.CSharpCodeProvider
    $taskCompilerParameters = New-Object CodeDom.Compiler.CompilerParameters
    $taskCompilerParameters.GenerateExecutable = $true
    $taskCompilerParameters.OutputAssembly = $taskCrashPath
    $taskCompilerParameters.CompilerOptions = '/platform:x64 /target:winexe /optimize'
    [void]$taskCompilerParameters.ReferencedAssemblies.Add('System.dll')
    try {
        $taskCompilerResult = $taskCompiler.CompileAssemblyFromSource($taskCompilerParameters,@'
using System; using System.IO; using System.Diagnostics; using System.Threading; using System.Text.RegularExpressions;
public static class FastShotCrashFixture {
 public static void Main(string[] args) {
  if(args.Length>=2 && args[0]=="--update-trial") {
   string text=File.ReadAllText(Path.Combine(args[1],"trial.json"));
   string nonce=Regex.Match(text,"\"nonce\"\\s*:\\s*\"([^\"]+)\"").Groups[1].Value;
   File.WriteAllText(Path.Combine(args[1],"started.json"),"{\"nonce\":\""+nonce+"\",\"pid\":"+Process.GetCurrentProcess().Id+"}");
   Thread.Sleep(1500);
  }
  Environment.Exit(42);
 }
}
'@)
        if ($taskCompilerResult.Errors.HasErrors) { throw ($taskCompilerResult.Errors | Out-String) }
    }
    finally { $taskCompiler.Dispose() }
    return $taskCrashPath
}
function Register-UpdateChild([object]$Info) {
    $taskOwnedChild = Get-Process -Id $Info.ProcessId
    $taskSession.RegisterProcess($taskOwnedChild)
    $taskProcesses.Add($taskOwnedChild)
    return $taskOwnedChild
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
            [IO.File]::WriteAllText((Join-Path $taskOutput 'startup-backup.json'),(@{exists=$taskHadStartup;value=$taskOldStartup;kind=[string]$taskOldKind} | ConvertTo-Json),[Text.UTF8Encoding]::new($false))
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

            # Use identical valid binaries with a fixture release version. All
            # descendants inherit the test session's process job and cleanup.
            $taskPendingFile = Join-Path $taskConfig 'pending-update.json'
            $taskStage = New-PendingFixture 'next-launch'
            $taskHash = (Get-FileHash -LiteralPath $taskTarget -Algorithm SHA256).Hash.ToLowerInvariant()
            $taskTray = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskTray)
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskTray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'test tray starts'
            if (-not [IO.File]::Exists($taskPendingFile)) { throw 'Saved opt out did not prevent startup installation' }
            Set-UpdatePreference $true
            [UpdatesProbe]::SettingsChanged([UpdatesProbe]::Find($taskTray.Id,'ScreenTextTrayHost'))
            Start-Sleep -Milliseconds 1800
            $taskSession.RequireActive()
            if ($taskTray.HasExited -or -not [IO.File]::Exists((Join-Path $taskStage 'next.exe'))) { throw 'A working app restarted automatically' }
            $taskDuplicate = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskDuplicate)
            Wait-UpdateCondition { $taskDuplicate.HasExited } 'duplicate launch exits without applying update'
            if ($taskTray.HasExited -or -not [IO.File]::Exists($taskPendingFile)) { throw 'A duplicate launch disturbed the running app' }
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskTray.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskTray.HasExited } 'ordinary tray exit'
            if (-not [IO.File]::Exists((Join-Path $taskStage 'next.exe'))) { throw 'Verified download did not survive exit' }
            $taskStartup = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskStartup)
            Wait-UpdateCondition {
                $script:taskRestartInfo = Find-UpdatedProcess
                return $null -ne $script:taskRestartInfo
            } 'pending update applies at the next normal launch'
            $taskRestarted = Register-UpdateChild $script:taskRestartInfo
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskRestarted.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'restarted tray ready'
            Wait-UpdateCondition { -not [IO.Directory]::Exists($taskStage) } 'staging cleanup after helper exit'
            if ([IO.File]::Exists($taskPendingFile)) { throw 'Applied pending manifest was not cleared' }
            if ((Get-FileHash -LiteralPath $taskTarget -Algorithm SHA256).Hash.ToLowerInvariant() -ne $taskHash) { throw 'Installed file differs from verified fixture' }
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskRestarted.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskRestarted.HasExited } 'updated tray closes'
            Write-Output 'Opt out, no runtime restart, duplicate launch, cache survives exit, next-launch install and cleanup: OK'

            Set-UpdatePreference $false
            $taskStage = New-PendingFixture 'manual'
            $taskTray = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskTray)
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskTray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'manual test tray ready'
            $taskSettings = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -ArgumentList '--settings' -WindowStyle Normal -PassThru
            $taskProcesses.Add($taskSettings)
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowVisible([UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')) } 'pending settings visible'
            $taskWindow = [UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')
            [UpdatesProbe]::Tab($taskWindow,2)
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowEnabled([UpdatesProbe]::GetDlgItem($taskWindow,42)) } 'manual install available for cached update'
            Start-Sleep -Milliseconds 250
            Save-UpdateWindow $taskWindow (Join-Path $taskOutput 'pending-update.png')
            [UpdatesProbe]::Click($taskWindow,42)
            Wait-UpdateCondition { $taskTray.HasExited -and $taskSettings.HasExited } 'explicit restart closes old app and settings'
            Wait-UpdateCondition { $script:taskRestartInfo = Find-UpdatedProcess; return $null -ne $script:taskRestartInfo } 'manual restart launches updated tray'
            $taskRestarted = Register-UpdateChild $script:taskRestartInfo
            Wait-UpdateCondition {
                $script:taskReopenedSettings = Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.ExecutablePath -eq $taskTarget -and $_.CommandLine -match '--settings' } | Select-Object -First 1
                return $null -ne $script:taskReopenedSettings
            } 'manual update reopens settings'
            $taskSettings = Register-UpdateChild $script:taskReopenedSettings
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowVisible([UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')) } 'reopened settings visible'
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings'))
            Wait-UpdateCondition { $taskSettings.HasExited } 'reopened settings close'
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskRestarted.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'manual updated tray ready'
            Wait-UpdateCondition { -not [IO.Directory]::Exists($taskStage) } 'manual update cleanup'
            if (([IO.File]::ReadAllText($taskConfigFile) | ConvertFrom-Json).auto_update -ne $false) { throw 'Update changed saved preferences' }
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskRestarted.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskRestarted.HasExited } 'manual updated tray closes'
            Write-Output 'Explicit update and restart now, settings reopen, disabled automatic updates preserved: OK'

            Set-UpdatePreference $true
            $taskStage = New-PendingFixture 'corrupt'
            [IO.File]::WriteAllBytes((Join-Path $taskStage 'next.exe'),[byte[]](0,1,2,3))
            $taskFallback = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskFallback)
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskFallback.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'old app starts despite damaged pending binary'
            if ([IO.File]::Exists($taskPendingFile)) { throw 'Corrupt pending manifest should be discarded' }
            if ([IO.Directory]::Exists($taskStage)) { throw 'Corrupt cached files were not cleaned up' }
            if ((Get-FileHash -LiteralPath $taskTarget -Algorithm SHA256).Hash.ToLowerInvariant() -ne $taskHash) { throw 'Corrupt cache changed the installed app' }
            Write-Output 'Corrupt startup cache rejected; existing app remains usable: OK'
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskFallback.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskFallback.HasExited } 'corrupt-cache fallback closes'

            $taskStage = New-PendingFixture 'clean-trial-exit'
            $taskStartup = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskStartup)
            Wait-UpdateCondition { $script:taskRestartInfo = Find-UpdatedProcess; return $null -ne $script:taskRestartInfo } 'new process for early clean exit'
            $taskTrialProcess = Register-UpdateChild $script:taskRestartInfo
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskTrialProcess.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'trial tray ready for explicit close'
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskTrialProcess.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskTrialProcess.HasExited } 'user closes trial app normally'
            Wait-UpdateCondition { ([IO.File]::ReadAllText((Join-Path $taskStage 'trial.json')) | ConvertFrom-Json).state -eq 'healthy' } 'clean exit confirms update without relaunch'
            Wait-UpdateCondition { @(Get-CimInstance Win32_Process -Filter "Name = 'helper.exe'" | Where-Object { $_.ExecutablePath -eq (Join-Path $taskStage 'helper.exe') }).Count -eq 0 } 'clean-exit helper finishes'
            if (@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.ExecutablePath -eq $taskTarget }).Count -ne 0) { throw 'User exit unexpectedly restarted the app' }
            $taskCleanupLaunch = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskCleanupLaunch)
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskCleanupLaunch.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'normal launch after clean exit'
            Wait-UpdateCondition { -not [IO.Directory]::Exists($taskStage) } 'confirmed clean-exit backup collected'
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskCleanupLaunch.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskCleanupLaunch.HasExited } 'cleanup launch closes'
            Write-Output 'User exit during verification commits the update and does not reopen the app: OK'

            $taskBrokenBinary = New-CrashFixture
            $taskStage = New-PendingFixture 'startup-crash' $taskBrokenBinary
            $taskStartup = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskStartup)
            Wait-UpdateCondition {
                $script:taskRollbackInfo = Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.ExecutablePath -eq $taskTarget -and $_.CommandLine -match '--cleanup-update' } | Select-Object -First 1
                return $null -ne $script:taskRollbackInfo
            } 'crashing new version rolls back and restarts the previous app'
            $taskRestored = Register-UpdateChild $script:taskRollbackInfo
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskRestored.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'previous app tray restored'
            Wait-UpdateCondition { -not [IO.Directory]::Exists($taskStage) } 'crash rollback cleanup'
            if ((Get-FileHash -LiteralPath $taskTarget -Algorithm SHA256).Hash.ToLowerInvariant() -ne $taskHash) { throw 'Startup rollback did not restore original binary' }
            $taskStatus = [IO.File]::ReadAllText((Join-Path $taskConfig 'update-status.json')) | ConvertFrom-Json
            if ($taskStatus.phase -ne 'error' -or -not $taskStatus.failed_update.startup_failure) { throw 'Crashing release was not excluded from automatic retries' }
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskRestored.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskRestored.HasExited } 'restored app closes'
            Write-Output 'A version that reports ready and then crashes is rolled back; the bad asset is blocked: OK'

            # Simulate a shutdown between file replacement and startup confirmation.
            # Process exit can precede release of its executable image mapping.
            # Wait for that test fixture to become writable before modifying it.
            Wait-UpdateCondition {
                try { $taskFixtureAppend = [IO.File]::Open($taskTarget,[IO.FileMode]::Append) }
                catch [IO.IOException] { return $false }
                try { $taskOverlay = [Text.Encoding]::ASCII.GetBytes('FastShot interrupted startup fixture'); $taskFixtureAppend.Write($taskOverlay,0,$taskOverlay.Length) }
                finally { $taskFixtureAppend.Dispose() }
                return $true
            } 'previous executable image released'
            $taskStage = New-PendingFixture 'interrupted-trial'
            $taskInterruptedPending = [IO.File]::ReadAllText($taskPendingFile) | ConvertFrom-Json
            Copy-Item -LiteralPath $taskBinary -Destination (Join-Path $taskStage 'previous.exe')
            Copy-Item -LiteralPath $taskBinary -Destination (Join-Path $taskStage 'helper.exe')
            $taskTrial = @{target=$taskTarget;previous_sha256=$taskHash;candidate_sha256=$taskInterruptedPending.sha256;previous_version='0.2.6';release=$taskInterruptedPending.release;nonce=[Guid]::NewGuid().ToString('N');state='pending'}
            [IO.File]::WriteAllText((Join-Path $taskStage 'trial.json'),($taskTrial | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
            [IO.File]::Delete((Join-Path $taskStage 'next.exe'))
            [IO.File]::Delete($taskPendingFile)
            $taskRecoveryLaunch = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskRecoveryLaunch)
            Wait-UpdateCondition {
                $script:taskRollbackInfo = Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.ExecutablePath -eq $taskTarget -and $_.CommandLine -match '--cleanup-update' } | Select-Object -First 1
                return $null -ne $script:taskRollbackInfo
            } 'next normal launch recovers an interrupted startup trial'
            $taskRecovered = Register-UpdateChild $script:taskRollbackInfo
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskRecovered.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'recovered tray ready'
            Wait-UpdateCondition { -not [IO.Directory]::Exists($taskStage) } 'interrupted trial backup collected after rollback'
            if ((Get-FileHash -LiteralPath $taskTarget -Algorithm SHA256).Hash.ToLowerInvariant() -ne $taskHash) { throw 'Interrupted trial recovery changed original binary' }
            Write-Output 'Interrupted verification is recovered on the next launch using the verified backup: OK'
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskRecovered.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition { $taskRecovered.HasExited } 'recovered app closes before hotkey conflict case'

            # Occupy the configured capture shortcut before the next-launch
            # update, so the new version deterministically encounters a conflict.
            $taskStage = New-PendingFixture 'hotkey-conflict'
            if (-not [UpdatesProbe]::Reserve(6141,7,119)) { throw [FastShot.Testing.TestEnvironmentException]::new('Could not reserve the test capture shortcut',$null) }
            $taskConflictStartup = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskConflictStartup)
            Wait-UpdateCondition { $script:taskRestartInfo = Find-UpdatedProcess; return $null -ne $script:taskRestartInfo } 'updated app starts despite occupied shortcut'
            $taskConflictTray = Register-UpdateChild $script:taskRestartInfo
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskConflictTray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'degraded tray remains available'
            $taskTrayWindow = [UpdatesProbe]::Find($taskConflictTray.Id,'ScreenTextTrayHost')
            if ([UpdatesProbe]::HotkeyMask($taskTrayWindow) -ne 1) { throw 'Only the occupied capture shortcut should be unavailable' }
            if ([UpdatesProbe]::Reserve(6142,7,120)) { throw 'The free quick capture shortcut was not registered' }
            $taskSettings = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -ArgumentList '--settings' -WindowStyle Normal -PassThru
            $taskProcesses.Add($taskSettings)
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowVisible([UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')) } 'settings usable during shortcut conflict'
            $taskWindow = [UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')
            Wait-UpdateCondition { [UpdatesProbe]::ControlText($taskWindow,47).Contains('F8') } 'occupied shortcut explained in settings'
            Save-UpdateWindow $taskWindow (Join-Path $taskOutput 'hotkey-conflict.png')
            if ([UpdatesProbe]::Checked($taskWindow,40)) { [UpdatesProbe]::Tab($taskWindow,2); [UpdatesProbe]::Click($taskWindow,40) }
            [UpdatesProbe]::Click($taskWindow,10)
            Wait-UpdateCondition { ([IO.File]::ReadAllText($taskConfigFile) | ConvertFrom-Json).auto_update -eq $false } 'unrelated preferences apply despite an unchanged occupied shortcut'
            Wait-UpdateCondition { -not [IO.Directory]::Exists($taskStage) } 'hotkey conflict does not cause update rollback' 25
            $taskStatus = [IO.File]::ReadAllText((Join-Path $taskConfig 'update-status.json')) | ConvertFrom-Json
            if ($taskStatus.phase -ne 'idle' -or $taskStatus.failed_update) { throw 'Shortcut conflict was treated as a broken release' }

            # A failed preference write must restore the previous profile even
            # when one of its shortcuts was already unavailable on startup.
            [UpdatesProbe]::Tab($taskWindow,1)
            [UpdatesProbe]::SetBinding($taskWindow,100,0x779)
            $taskOldAttributes = [IO.File]::GetAttributes($taskConfigFile)
            try {
                [IO.File]::SetAttributes($taskConfigFile,($taskOldAttributes -bor [IO.FileAttributes]::ReadOnly))
                [UpdatesProbe]::Click($taskWindow,10)
                Wait-UpdateCondition { [UpdatesProbe]::Find($taskSettings.Id,'#32770') -ne [IntPtr]::Zero } 'save failure reported'
                if ([UpdatesProbe]::HotkeyMask($taskTrayWindow) -ne 1) { throw 'Failed preference save lost the original degraded hotkey profile' }
                if (-not [UpdatesProbe]::Reserve(6143,7,121)) { throw 'Failed preference save left the new shortcut active' }
                [UpdatesProbe]::Release(6143)
                Close-UpdateDialog ([UpdatesProbe]::Find($taskSettings.Id,'#32770'))
                Wait-UpdateCondition { [UpdatesProbe]::Find($taskSettings.Id,'#32770') -eq [IntPtr]::Zero } 'save failure dialog closes'
            }
            finally { [IO.File]::SetAttributes($taskConfigFile,$taskOldAttributes) }
            if (-not [UpdatesProbe]::Reserve(6143,7,121)) { throw 'Could not reserve the conflicting replacement shortcut' }
            [UpdatesProbe]::Click($taskWindow,10)
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskSettings.Id,'#32770') -ne [IntPtr]::Zero } 'conflicting new shortcut rejected'
            Close-UpdateDialog ([UpdatesProbe]::Find($taskSettings.Id,'#32770'))
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskSettings.Id,'#32770') -eq [IntPtr]::Zero } 'shortcut conflict dialog closes'
            if (([IO.File]::ReadAllText($taskConfigFile) | ConvertFrom-Json).hotkeys.capture.key -ne 119) { throw 'Conflicting replacement changed saved preferences' }
            if ([UpdatesProbe]::HotkeyMask($taskTrayWindow) -ne 1) { throw 'Conflicting replacement damaged the previous profile' }
            if ([UpdatesProbe]::Reserve(6142,7,120)) { throw 'Conflict handling released the working quick capture shortcut' }
            [UpdatesProbe]::Release(6143)
            [UpdatesProbe]::SetBinding($taskWindow,100,0x777)
            [UpdatesProbe]::Release(6141)
            Wait-UpdateCondition { [UpdatesProbe]::HotkeyMask($taskTrayWindow) -eq 0 } 'freed shortcut registered automatically' 12
            Wait-UpdateCondition { [UpdatesProbe]::ControlText($taskWindow,47) -eq '' } 'conflict notice clears automatically'
            if ([UpdatesProbe]::Reserve(6141,7,119)) { throw 'Recovered capture shortcut is not owned by the app' }
            [UpdatesProbe]::Close($taskWindow)
            Wait-UpdateCondition { $taskSettings.HasExited } 'conflict settings close'
            Write-Output 'Shortcut conflict keeps the update and free shortcut active; settings rollback, strict edits and automatic recovery: OK'
            Write-Output "Verification artifacts: $taskOutput"
        }
        finally {
            foreach ($taskReservation in @(6141,6142,6143)) { [UpdatesProbe]::Release($taskReservation) }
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
