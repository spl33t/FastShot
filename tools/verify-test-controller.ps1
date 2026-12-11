param([string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
$source=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
$match=[regex]::Match($source,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $match.Groups[1].Value
Add-Type -ReferencedAssemblies System.Drawing,System.Windows.Forms -TypeDefinition @'
using System;using System.Drawing;using System.Runtime.InteropServices;using System.Windows.Forms;
public static class ControllerProbe {
 delegate bool Callback(IntPtr window,IntPtr parameter);
 [DllImport("user32.dll")]static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr window,System.Text.StringBuilder text,int length);
 public static IntPtr Find(uint wanted,string kind){IntPtr found=IntPtr.Zero;EnumWindows((w,p)=>{uint id;GetWindowThreadProcessId(w,out id);var text=new System.Text.StringBuilder(128);GetClassNameW(w,text,128);if(id==wanted&&text.ToString()==kind){found=w;return false;}return true;},IntPtr.Zero);return found;}
 [DllImport("user32.dll")]public static extern bool GetWindowDisplayAffinity(IntPtr window,out uint affinity);
 public static void Save(IntPtr window,int width,int height,string path){var form=Control.FromHandle(window);form.Invoke(new Action(()=>{using(var bitmap=new Bitmap(width,height)){form.DrawToBitmap(bitmap,new Rectangle(0,0,width,height));bitmap.Save(path);}}));}
}
'@
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$session=New-InteractiveTestSession
Connect-InteractiveInputGuard $session ([DetachProbe])
$output=Join-Path $PSScriptRoot ('..\artifacts\controller-verification\'+[Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($output)
$oldConfig=$env:FASTSHOT_CONFIG_DIR
try {
 $session.WaitForStart('Окно тестов: захват и горячая клавиша Stop','Проверка исключения окна из снимка и настоящей комбинации остановки. После неё будет контрольный рестарт.')
 [DetachProbe]::StartFixture()
 $screen=[Windows.Forms.Screen]::PrimaryScreen.Bounds
 [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr]::Zero,$screen.Left,$screen.Top,$screen.Width,$screen.Height,0x50)
 Start-Sleep -Milliseconds 250
 $bounds=New-Object DetachProbe+RECT
 [void][DetachProbe]::GetWindowRect($session.ControlWindow,[ref]$bounds)
 $affinity=[uint32]0
 if(-not [ControllerProbe]::GetWindowDisplayAffinity($session.ControlWindow,[ref]$affinity) -or $affinity -ne 0x11){throw 'Capture exclusion is missing'}
 if(-not [DetachProbe]::IsWindowVisible($session.ControlWindow)){throw 'Controller is hidden while running'}
 [ControllerProbe]::Save($session.ControlWindow,($bounds.Right-$bounds.Left),($bounds.Bottom-$bounds.Top),(Join-Path $output 'running.png'))
 $pixel=[DetachProbe]::Pixel(($bounds.Left+30),($bounds.Top+90))
 if($pixel.R -ne 240 -or $pixel.G -ne 245 -or $pixel.B -ne 251){throw "Controller appeared in GDI screen capture: $pixel"}
 $env:FASTSHOT_CONFIG_DIR=Join-Path $output 'config'
 [void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
 [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),'{"hotkeys":{"capture":{"key":119,"control":true,"alt":true,"shift":false}}}')
 $tray=Start-InteractiveProcess -Session $session -FilePath ([IO.Path]::GetFullPath($Executable)) -PassThru
 $deadline=[DateTime]::UtcNow.AddSeconds(5);$trayWindow=[IntPtr]::Zero
 while($trayWindow -eq [IntPtr]::Zero -and [DateTime]::UtcNow -lt $deadline){$session.RequireActive();$trayWindow=[ControllerProbe]::Find($tray.Id,'ScreenTextTrayHost');Start-Sleep -Milliseconds 30}
 if($trayWindow -eq [IntPtr]::Zero){throw 'Test tray did not start'}
 [void][DetachProbe]::PostMessageW($trayWindow,0x111,[IntPtr]3,[IntPtr]::Zero)
 $deadline=[DateTime]::UtcNow.AddSeconds(5);$child=$null
 while(-not $child -and [DateTime]::UtcNow -lt $deadline){$session.RequireActive();$child=Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--settings'} | Select-Object -First 1;Start-Sleep -Milliseconds 30}
 if(-not $child){throw 'Test settings child did not start'}
 # Deliberately leave this child unregistered: its parent job must own it.
 $settings=Get-Process -Id $child.ProcessId;$null=$settings.Handle
 if(-not [DetachProbe]::ActivateFixture()){throw 'Cannot focus fixture for hotkey check'}
 if($session.StopShortcut -eq 'Ctrl+Alt+Pause'){$keys=@(17,18,19)}else{$keys=@(17,16,121)}
 foreach($key in $keys){[DetachProbe]::keybd_event($key,0,0,[UIntPtr]::Zero)}
 foreach($key in @($keys[2],$keys[1],$keys[0])){[DetachProbe]::keybd_event($key,0,2,[UIntPtr]::Zero)}
 $deadline=[DateTime]::UtcNow.AddSeconds(2)
 while($session.IsActive -and [DateTime]::UtcNow -lt $deadline){Start-Sleep -Milliseconds 20}
 if($session.IsActive){throw 'Reserved global Stop hotkey did not stop the attempt'}
 if(-not $tray.WaitForExit(3000) -or -not $settings.WaitForExit(3000)){throw 'Stop left a test parent or unregistered child alive'}
 $failure=$session.ClassifyFailure([OperationCanceledException]::new('Контрольная остановка горячей клавишей'))
 if([FastShot.Testing.InteractiveTestSession]::FailureStatus($failure) -ne 'cancelled'){throw 'Hotkey Stop was not classified as manual cancellation'}
 [DetachProbe]::StopFixture()
 $session.ReadyForRetry()
 $frozen=$session.Snapshot().Status
 Start-Sleep -Milliseconds 350
 if($session.IsActive -or $frozen -ne $session.Snapshot().Status){throw 'Manual Stop failed to freeze the stopwatch'}
 $session.RequestRestart()
 $session.WaitForAttempt()
 $session.RequireActive()
 $session.CompleteCase()
 [pscustomobject]@{affinity=$affinity;capture_pixel=$pixel;shortcut=$session.StopShortcut;job_child_cleanup=$true;results=$session.Results} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $output 'result.json') -Encoding UTF8
 Write-Output "Controller visible, excluded from GDI capture, hotkey Stop and restart: OK; $output"
} catch { throw $session.ClassifyFailure($_.Exception.GetBaseException()) }
finally {[DetachProbe]::StopFixture();$session.Dispose();$env:FASTSHOT_CONFIG_DIR=$oldConfig;Save-InteractiveTestReport $session}
