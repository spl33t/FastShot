param([string]$Package)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Drawing,UIAutomationClient,UIAutomationTypes,System.IO.Compression.FileSystem
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class InstallationProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 public delegate bool Callback(IntPtr window,IntPtr parameter);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left,Top,Right,Bottom; }
 [DllImport("user32.dll")] static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent,Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr window,StringBuilder text,int count);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window,StringBuilder text,int count);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window,int id);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window,out RECT rect);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
 [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 public static IntPtr Find(uint wanted,string value,bool title) { IntPtr found=IntPtr.Zero; EnumWindows((window,p)=> { uint process; GetWindowThreadProcessId(window,out process); if(process!=wanted)return true; var text=new StringBuilder(512); if(title)GetWindowTextW(window,text,512);else GetClassNameW(window,text,512);if((title&&text.ToString().Contains(value))||(!title&&text.ToString()==value)){found=window;return false;}return true;},IntPtr.Zero);return found; }
 public static bool ControlEnabled(IntPtr parent,int id) { IntPtr child=GetDlgItem(parent,id);return child!=IntPtr.Zero&&IsWindowEnabled(child); }
 public static void Click(IntPtr parent,int id) { using(var permit=InputPermit(false)){InputGuard();IntPtr child=GetDlgItem(parent,id);if(child==IntPtr.Zero||!IsWindowEnabled(child)||!PostMessageW(child,0xf5,IntPtr.Zero,IntPtr.Zero))throw new InvalidOperationException("Test control is unavailable: "+id);} }
 public static void Close(IntPtr window) { using(var permit=InputPermit(false)){InputGuard();PostMessageW(window,0x10,IntPtr.Zero,IntPtr.Zero);} }
 public static void Tab(IntPtr parent,int index) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(GetDlgItem(parent,30),0x1330,new IntPtr(index),IntPtr.Zero);} }
 public static void DialogButton(IntPtr window,int id) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(window,0x466,new IntPtr(id),IntPtr.Zero);} }
 public static void Activate(IntPtr window) { using(var permit=InputPermit(false)){InputGuard();SetForegroundWindow(window);} }
 public static bool Checked(IntPtr parent,int id) { return SendMessageW(GetDlgItem(parent,id),0xf0,IntPtr.Zero,IntPtr.Zero).ToInt32()==1; }
 public static string Describe(uint wanted) { var result=new StringBuilder();EnumWindows((window,p)=>{uint pid;GetWindowThreadProcessId(window,out pid);if(pid==wanted){var cls=new StringBuilder(256);var title=new StringBuilder(1024);GetClassNameW(window,cls,256);GetWindowTextW(window,title,1024);result.AppendLine(cls+" visible="+IsWindowVisible(window)+" title="+title);EnumChildWindows(window,(child,x)=>{var name=new StringBuilder(256);GetClassNameW(child,name,256);result.AppendLine(" child "+name+" id="+GetDlgCtrlID(child)+" visible="+IsWindowVisible(child));return true;},IntPtr.Zero);}return true;},IntPtr.Zero);return result.ToString(); }
}
'@
[void][InstallationProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $Package) {
    $Package = (Get-ChildItem -Path (Join-Path $taskRoot 'artifacts/releases/*/*-full.nupkg') -File | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
}
if (-not $Package) { throw 'Build the installer first with tools/build-release.ps1' }
$taskPackage = (Get-Item -LiteralPath $Package).FullName
if ([IO.Path]::GetFileName($taskPackage) -notmatch '^FastShot-(.+)-full\.nupkg$') { throw 'Expected a FastShot full update package' }
$taskBaseVersion = $Matches[1]
$taskDotnet = (Get-Command dotnet -ErrorAction Stop).Source
$taskSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskSession ([InstallationProbe])
function Wait-Installation([scriptblock]$Condition,[string]$Description,[int]$Seconds=30) {
    $taskDeadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $taskSession.RequireActive()
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $taskDeadline)
    if ($taskOutput) {
        $taskDiagnostic = @("Timed out: $Description")
        foreach ($taskCandidate in @(Get-FixtureProcesses)) {
            $taskDiagnostic += "PID $($taskCandidate.Id): $([InstallationProbe]::Describe($taskCandidate.Id))"
        }
        if ($taskSettingsProcess -and $taskSettingsProcess.HasExited) { $taskDiagnostic += "Settings process exited: $($taskSettingsProcess.ExitCode)" }
        [IO.File]::WriteAllLines((Join-Path $taskOutput 'timeout.txt'),[string[]]$taskDiagnostic)
    }
    throw "Timed out: $Description"
}
function Get-FixtureProcesses {
    $taskSession.RequireActive()
    $taskPrefix = $taskInstall.TrimEnd('\') + '\'
    foreach ($taskCandidate in @(Get-Process -Name FastShot,Update -ErrorAction SilentlyContinue)) {
        try {
            if ($taskCandidate.Path -and $taskCandidate.Path.StartsWith($taskPrefix,[StringComparison]::OrdinalIgnoreCase)) {
                if ($taskKnown.Add($taskCandidate.Id)) { $taskSession.RegisterProcess($taskCandidate) }
                $taskCandidate
            }
        } catch { if (-not $taskCandidate.HasExited) { throw } }
    }
}
function Find-FixtureWindow([string]$Value,[bool]$Title=$false) {
    foreach ($taskCandidate in @(Get-FixtureProcesses)) {
        $taskFound = [InstallationProbe]::Find($taskCandidate.Id,$Value,$Title)
        if ($taskFound -ne [IntPtr]::Zero -and ($Value -eq 'ScreenTextTrayHost' -or [InstallationProbe]::IsWindowVisible($taskFound))) {
            return [pscustomobject]@{Process=$taskCandidate;Window=$taskFound}
        }
    }
    return $null
}
function Run-FixtureTool([string]$File,[string[]]$Arguments,[string]$Description) {
    $taskCommand = Start-InteractiveProcess -Session $taskSession -FilePath $File -ArgumentList $Arguments -WorkingDirectory $taskRoot -PassThru
    Wait-Installation { $taskCommand.HasExited } $Description 90
    if ($taskCommand.ExitCode -ne 0) { throw "$Description failed: $($taskCommand.ExitCode)" }
}
function Save-InstallationWindow([IntPtr]$Window,[string]$Path) {
    $taskSession.RequireActive()
    Wait-Installation { [InstallationProbe]::IsWindowVisible($Window) } 'welcome is visible'
    [InstallationProbe]::Activate($Window)
    Wait-Installation { [InstallationProbe]::GetForegroundWindow() -eq $Window } 'welcome is in front for its screenshot'
    Start-Sleep -Milliseconds 250
    $taskSession.RequireActive()
    $taskRect = New-Object InstallationProbe+RECT
    [void][InstallationProbe]::GetWindowRect($Window,[ref]$taskRect)
    $taskBitmap = New-Object Drawing.Bitmap(($taskRect.Right-$taskRect.Left),($taskRect.Bottom-$taskRect.Top))
    $taskGraphics = [Drawing.Graphics]::FromImage($taskBitmap)
    try { $taskGraphics.CopyFromScreen($taskRect.Left,$taskRect.Top,0,0,$taskBitmap.Size); $taskBitmap.Save($Path) }
    finally { $taskGraphics.Dispose(); $taskBitmap.Dispose() }
}
try {
    Invoke-InteractiveScenario $taskSession 'Установка и обновление FastShot' 'Отдельная установка: приветствие, автозапуск, обновление из локального пакета, тихий запуск в трей и удаление. Автозапуск пользователя будет восстановлен.' {
        $taskId = 'FastShot.Test.' + [Guid]::NewGuid().ToString('N')
        $taskTitle = 'FastShot Test ' + [Guid]::NewGuid().ToString('N')
        $taskOutput = Join-Path $taskRoot ('artifacts\installation-verification\' + $taskId)
        $taskPayload = Join-Path $taskOutput 'payload'
        $taskInstall = Join-Path $taskOutput 'installed'
        $taskLauncherPath = Join-Path $taskInstall ($taskTitle + '.exe')
        $taskConfig = Join-Path $taskOutput 'config'
        $taskFeed = Join-Path $taskOutput 'feed'
        $taskInitial = Join-Path $taskOutput 'initial'
        $taskKnown = New-Object 'Collections.Generic.HashSet[int]'
        $taskOldConfig = $env:FASTSHOT_CONFIG_DIR
        $taskOldSource = $env:FASTSHOT_TEST_UPDATE_SOURCE
        $taskRunKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
        $taskHadStartup = @($taskRunKey.GetValueNames()) -contains 'FastShot'
        $taskOldStartup = $taskRunKey.GetValue('FastShot',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $taskOldKind = if ($taskHadStartup) { $taskRunKey.GetValueKind('FastShot') } else { $null }
        $taskShortcut = Join-Path ([Environment]::GetFolderPath('StartMenu')) "Programs\$taskTitle.lnk"
        try {
            [void][IO.Directory]::CreateDirectory($taskPayload)
            [void][IO.Directory]::CreateDirectory($taskConfig)
            $taskArchive = [IO.Compression.ZipFile]::OpenRead($taskPackage)
            try {
                foreach ($taskName in @('FastShot.exe','README.txt','THIRD_PARTY_NOTICES.txt','RELEASE_NOTES.md')) {
                    [IO.Compression.ZipFileExtensions]::ExtractToFile($taskArchive.GetEntry("lib/app/$taskName"),(Join-Path $taskPayload $taskName))
                }
            } finally { $taskArchive.Dispose() }
            $taskConfigFile = Join-Path $taskConfig 'settings.json'
            [IO.File]::WriteAllText($taskConfigFile,'{"autostart":true,"auto_update":false,"hotkeys":{"capture":{"key":119,"control":true,"alt":true,"shift":true},"capture_screen":{"key":118,"control":true,"alt":true,"shift":true}}}',[Text.UTF8Encoding]::new($false))
            $taskSentinel = Join-Path $taskConfig 'preserve-user-data.txt'
            [IO.File]::WriteAllText($taskSentinel,'FastShot test data')
            $env:FASTSHOT_CONFIG_DIR = $taskConfig
            $env:FASTSHOT_TEST_UPDATE_SOURCE = $taskFeed
            $taskQuotedPayload = '"' + $taskPayload + '"'
            foreach ($taskVersion in @($taskBaseVersion,'99.0.0')) {
                $taskDestination = if ($taskVersion -eq $taskBaseVersion) { $taskInitial } else { $taskFeed }
                Run-FixtureTool $taskDotnet @('tool','run','vpk','--','pack','--packId',$taskId,'--packVersion',$taskVersion,
                    '--packDir',$taskQuotedPayload,'--mainExe','FastShot.exe','--packTitle',('"'+$taskTitle+'"'),
                    '--outputDir',('"'+$taskDestination+'"'),'--noPortable','--delta','None','--shortcuts','StartMenuRoot',
                    '--icon',('"'+(Join-Path $taskRoot 'assets\fastshot.ico')+'"'),
                    '--splashImage',('"'+(Join-Path $taskRoot 'assets\installer-splash.png')+'"'),'--splashProgressColor','#7C3AED',
                    '--skip-updates','--legacyConsole') 'Build isolated installation fixture'
            }
            $taskSetup = (Get-ChildItem -LiteralPath $taskInitial -Filter '*-Setup.exe').FullName
            $taskInstaller = Start-InteractiveProcess -Session $taskSession -FilePath $taskSetup -ArgumentList @('--installto',('"'+$taskInstall+'"')) -WindowStyle Normal -PassThru
            Wait-Installation { $script:taskWelcome = Find-FixtureWindow 'установка завершена' $true; $null -ne $script:taskWelcome } 'installation confirms success'
            Wait-Installation { $script:taskTray = Find-FixtureWindow 'ScreenTextTrayHost'; $null -ne $script:taskTray } 'tray starts after installation'
            $taskElement = [Windows.Automation.AutomationElement]::FromHandle($script:taskWelcome.Window)
            $taskTexts = @($taskElement.FindAll([Windows.Automation.TreeScope]::Subtree,[Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }) -join ' '
            if ($taskTexts -notmatch 'Ctrl\+Alt\+Shift\+F8' -or $taskTexts -notmatch 'работает в фоне') { throw 'Welcome does not explain the configured hotkey and background operation' }
            Save-InstallationWindow $script:taskWelcome.Window (Join-Path $taskOutput 'welcome.png')
            if (-not (Test-Path -LiteralPath $taskLauncherPath) -or $taskRunKey.GetValue('FastShot') -ne ('"'+$taskLauncherPath+'"')) { throw 'Autostart must use the stable installed launcher' }
            if (-not (Test-Path -LiteralPath $taskShortcut)) { throw 'Start menu shortcut is missing' }
            $taskUninstall = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\Microsoft\Windows\CurrentVersion\Uninstall\$taskId")
            if (-not $taskUninstall) { throw 'Installed Apps entry is missing' }
            try { if ($taskUninstall.GetValue('DisplayName') -ne $taskTitle) { throw 'Incorrect Installed Apps display name' } } finally { $taskUninstall.Dispose() }
            [InstallationProbe]::DialogButton($script:taskWelcome.Window,101)
            Wait-Installation { $script:taskWelcome.Process.HasExited } 'welcome closes without stopping the tray'
            if ($script:taskTray.Process.HasExited) { throw 'Closing welcome stopped FastShot' }
            Write-Output 'Installer, welcome, configured hotkeys, startup launcher and Windows integration: OK'

            $taskSettingsProcess = Start-InteractiveProcess -Session $taskSession -FilePath (Join-Path $taskInstall 'current\FastShot.exe') -ArgumentList @('--settings') -WindowStyle Normal -PassThru
            Wait-Installation { $script:taskSettings = Find-FixtureWindow 'FastShotSettings'; $null -ne $script:taskSettings } 'settings opens'
            Save-InstallationWindow $script:taskSettings.Window (Join-Path $taskOutput 'settings.png')
            Wait-Installation { [InstallationProbe]::Checked($script:taskSettings.Window,20) } 'autostart checkbox reflects the enabled entry'
            [InstallationProbe]::Click($script:taskSettings.Window,20)
            Wait-Installation { -not [InstallationProbe]::Checked($script:taskSettings.Window,20) } 'autostart checkbox toggles'
            [InstallationProbe]::Click($script:taskSettings.Window,10)
            Wait-Installation { -not $taskRunKey.GetValue('FastShot') } 'autostart opt-out is applied'
            [InstallationProbe]::Tab($script:taskSettings.Window,2)
            $taskStatusFile = Join-Path $taskConfig 'update-status.json'
            # Entering this page starts its initial check. Wait for the actual
            # controls to reflect its completion before requesting another one.
            Wait-Installation {
                $taskStatus = [IO.File]::ReadAllText($taskStatusFile) | ConvertFrom-Json
                $taskStatus.phase -eq 'idle' -and $taskStatus.release.tag_name -eq 'v99.0.0'
            } 'Velopack finds the local fixture update'
            Wait-Installation { [InstallationProbe]::ControlEnabled($script:taskSettings.Window,41) } 'check button is ready'
            [InstallationProbe]::Click($script:taskSettings.Window,41)
            Wait-Installation { [InstallationProbe]::ControlEnabled($script:taskSettings.Window,42) } 'install button is ready'
            [InstallationProbe]::Click($script:taskSettings.Window,42)
            $taskOldTrayId = $script:taskTray.Process.Id
            Wait-Installation {
                [void]@(Get-FixtureProcesses)
                $taskManifest = Join-Path $taskInstall 'current\sq.version'
                (Test-Path -LiteralPath $taskManifest) -and ([IO.File]::ReadAllText($taskManifest) -match '<version>99\.0\.0</version>')
            } 'Velopack applies the update' 60
            Wait-Installation { $script:taskTray = Find-FixtureWindow 'ScreenTextTrayHost'; $null -ne $script:taskTray -and $script:taskTray.Process.Id -ne $taskOldTrayId } 'updated tray restarts'
            Wait-Installation { $script:taskSettings = Find-FixtureWindow 'FastShotSettings'; $null -ne $script:taskSettings } 'requested settings reopen after the update'
            if ($taskRunKey.GetValue('FastShot')) { throw 'Updating re-enabled disabled autostart' }
            if (Find-FixtureWindow 'установка завершена' $true) { throw 'Updating repeated the first-run welcome' }
            Write-Output 'Velopack check, download, package handoff, restart and preserved startup opt-out: OK'

            [InstallationProbe]::Close($script:taskSettings.Window)
            [InstallationProbe]::Close($script:taskTray.Window)
            Wait-Installation { @((Get-FixtureProcesses) | Where-Object { $_.ProcessName -eq 'FastShot' }).Count -eq 0 } 'installed app exits'
            $taskLauncher = Start-InteractiveProcess -Session $taskSession -FilePath $taskLauncherPath -PassThru
            Wait-Installation { $script:taskTray = Find-FixtureWindow 'ScreenTextTrayHost'; $null -ne $script:taskTray } 'stable launcher starts the tray'
            $taskQuietUntil = [DateTime]::UtcNow.AddSeconds(2)
            while ([DateTime]::UtcNow -lt $taskQuietUntil) {
                $taskSession.RequireActive()
                if ((Find-FixtureWindow 'установка завершена' $true) -or (Find-FixtureWindow 'FastShotSettings')) { throw 'A normal launch showed an unnecessary window' }
                Start-Sleep -Milliseconds 100
            }
            Run-FixtureTool (Join-Path $taskInstall 'Update.exe') @('uninstall','--silent') 'Uninstall isolated FastShot'
            Wait-Installation { -not (Test-Path -LiteralPath (Join-Path $taskInstall 'current\FastShot.exe')) } 'application files are uninstalled'
            if ($taskRunKey.GetValue('FastShot')) { throw 'Uninstall left a startup entry' }
            if (-not (Test-Path -LiteralPath $taskConfigFile) -or -not (Test-Path -LiteralPath $taskSentinel)) { throw 'Uninstall removed user preferences or data' }
            Write-Output 'Quiet background launch and uninstall preserving user data: OK'
            Write-Output "Verification artifacts: $taskOutput"
        }
        finally {
            $taskSession.CleanupAttemptProcesses()
            if ($taskHadStartup) { $taskRunKey.SetValue('FastShot',$taskOldStartup,$taskOldKind) } else { $taskRunKey.DeleteValue('FastShot',$false) }
            $taskRunKey.Dispose()
            $taskUninstallRoot = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Uninstall',$true)
            if ($taskUninstallRoot) { try { $taskUninstallRoot.DeleteSubKeyTree($taskId,$false) } finally { $taskUninstallRoot.Dispose() } }
            if (Test-Path -LiteralPath $taskShortcut) { Remove-Item -LiteralPath $taskShortcut -Force }
            $env:FASTSHOT_CONFIG_DIR = $taskOldConfig
            $env:FASTSHOT_TEST_UPDATE_SOURCE = $taskOldSource
        }
    }
}
finally { $taskSession.Dispose(); Save-InteractiveTestReport $taskSession }
