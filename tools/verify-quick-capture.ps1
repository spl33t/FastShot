param([string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object {$_.CommandLine -match '--capture|--demo|--detach|--settings'}).Count){throw 'Leave existing FastShot windows untouched before verification'}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,UIAutomationClient,UIAutomationTypes
foreach($file in @('verify-detach.ps1','verify-settings.ps1')) {
 $source=[IO.File]::ReadAllText((Join-Path $PSScriptRoot $file))
 $match=[regex]::Match($source,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
 Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $match.Groups[1].Value
}
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System,UIAutomationClient,UIAutomationTypes -TypeDefinition @'
using System;using System.Drawing;using System.Drawing.Imaging;using System.IO;using System.Runtime.InteropServices;using System.Windows.Forms;using System.Windows.Automation;
public static class QuickCaptureProbe {
 [StructLayout(LayoutKind.Sequential)]struct CursorInfo{public int Size,Flags;public IntPtr Cursor;public Point Position;}
 [StructLayout(LayoutKind.Sequential)]struct IconInfo{public int IsIcon;public uint X,Y;public IntPtr Mask,Color;}
 [DllImport("user32.dll")]public static extern uint GetClipboardSequenceNumber();
 [DllImport("user32.dll")]public static extern bool OpenClipboard(IntPtr window);
 [DllImport("user32.dll")]public static extern bool CloseClipboard();
 [DllImport("user32.dll")]public static extern IntPtr GetOpenClipboardWindow();
 [DllImport("user32.dll")]public static extern bool GetWindowDisplayAffinity(IntPtr window,out uint affinity);
 [DllImport("user32.dll")]public static extern IntPtr WindowFromPoint(Point point);
 [DllImport("user32.dll")]public static extern IntPtr GetAncestor(IntPtr window,uint flags);
 [DllImport("user32.dll")]static extern bool GetCursorInfo(ref CursorInfo info);
 [DllImport("user32.dll")]static extern bool GetIconInfo(IntPtr cursor,out IconInfo info);
 [DllImport("gdi32.dll")]static extern bool DeleteObject(IntPtr value);
 [DllImport("user32.dll")]static extern bool DrawIconEx(IntPtr dc,int x,int y,IntPtr icon,int w,int h,int step,IntPtr brush,int flags);
 [DllImport("shell32.dll")]public static extern int SHQueryUserNotificationState(out int state);
 public static IDataObject BackupClipboard(){var current=Clipboard.GetDataObject();if(current==null)return null;var copy=new DataObject();foreach(var format in current.GetFormats(false)){try{var value=current.GetData(format,false);var image=value as Image;if(image!=null)value=new Bitmap(image);var stream=value as MemoryStream;if(stream!=null)value=new MemoryStream(stream.ToArray());if(value!=null)copy.SetData(format,false,value);}catch{}}return copy;}
 static byte[] Pixels(Bitmap source){using(var image=new Bitmap(source.Width,source.Height,PixelFormat.Format32bppArgb)){using(var g=Graphics.FromImage(image))g.DrawImageUnscaled(source,0,0);var data=image.LockBits(new Rectangle(0,0,image.Width,image.Height),ImageLockMode.ReadOnly,PixelFormat.Format32bppArgb);try{var bytes=new byte[data.Stride*image.Height];Marshal.Copy(data.Scan0,bytes,0,bytes.Length);return bytes;}finally{image.UnlockBits(data);}}}
 static void Equal(Bitmap a,Bitmap b,string reason){if(a.Size!=b.Size)throw new Exception(reason+": dimensions");var x=Pixels(a);var y=Pixels(b);for(int i=0;i<x.Length;i++)if(x[i]!=y[i])throw new Exception(reason+": byte "+i);}
 public static void ClipboardMatches(string png,int width,int height){using(var expected=new Bitmap(png))using(var actual=Clipboard.GetImage()){if(actual==null||actual.Width!=width||actual.Height!=height)throw new Exception("Clipboard dimensions: expected "+width+"x"+height+", actual "+(actual==null?"none":actual.Width+"x"+actual.Height));using(var bitmap=new Bitmap(actual))Equal(expected,bitmap,"Clipboard differs from saved PNG");}}
 public static void CheckCursor(string without,string with,int originX,int originY){var cursor=new CursorInfo{Size=Marshal.SizeOf(typeof(CursorInfo))};if(!GetCursorInfo(ref cursor)||cursor.Flags!=1)throw new Exception("Test cursor is not visible");IconInfo info;if(!GetIconInfo(cursor.Cursor,out info))throw new Exception("Cannot inspect cursor hotspot");try{using(var baseline=new Bitmap(without))using(var expected=new Bitmap(baseline))using(var actual=new Bitmap(with)){using(var graphics=Graphics.FromImage(expected)){var dc=graphics.GetHdc();try{if(!DrawIconEx(dc,cursor.Position.X-originX-(int)info.X,cursor.Position.Y-originY-(int)info.Y,cursor.Cursor,0,0,0,IntPtr.Zero,3))throw new Exception("Cannot draw expected cursor");}finally{graphics.ReleaseHdc(dc);}}Equal(expected,actual,"Captured cursor pixels/hotspot differ");var a=Pixels(baseline);var b=Pixels(actual);bool changed=false;for(int i=0;i<a.Length;i++)if(a[i]!=b[i]){changed=true;break;}if(!changed)throw new Exception("Cursor preference had no effect");}}finally{DeleteObject(info.Mask);if(info.Color!=IntPtr.Zero)DeleteObject(info.Color);}}
 public static readonly System.Collections.Generic.List<string> NotificationDiagnostics=new System.Collections.Generic.List<string>();
 public static bool CopyNotificationVisible(){foreach(AutomationElement window in AutomationElement.RootElement.FindAll(TreeScope.Children,Condition.TrueCondition)){try{var name=window.Current.Name;var kind=window.Current.ClassName;if(name.IndexOf("FastShot",StringComparison.OrdinalIgnoreCase)<0&&name.IndexOf("notification",StringComparison.OrdinalIgnoreCase)<0&&name.IndexOf("уведомлен",StringComparison.OrdinalIgnoreCase)<0&&kind!="tooltips_class32"&&kind!="Windows.UI.Core.CoreWindow"&&kind!="Windows.UI.Composition.DesktopWindowContentBridge")continue;if(NotificationDiagnostics.Count<80)NotificationDiagnostics.Add(kind+" | "+name);foreach(AutomationElement child in window.FindAll(TreeScope.Subtree,Condition.TrueCondition)){var text=child.Current.Name;if(text.IndexOf("Скриншот скопирован в буфер обмена",StringComparison.OrdinalIgnoreCase)>=0)return true;}}catch(ElementNotAvailableException){}}return false;}

}
'@
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$session=New-InteractiveTestSession
Connect-InteractiveInputGuard $session ([DetachProbe])
Connect-InteractiveInputGuard $session ([SettingsProbe])
$root=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$output=Join-Path $root ('artifacts\quick-capture-verification\'+[Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($output)
$executablePath=[IO.Path]::GetFullPath($Executable)
function Wait-Quick([scriptblock]$Condition,[string]$Description){$deadline=[DateTime]::UtcNow.AddSeconds(8);do{$session.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 35}while([DateTime]::UtcNow -lt $deadline);throw "Timed out: $Description"}
function Write-QuickSettings { [IO.File]::WriteAllText($configFile,($preferences|ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false));if($trayWindow -ne [IntPtr]::Zero){[void][SettingsProbe]::SendMessageW($trayWindow,0x8003,[IntPtr]::Zero,[IntPtr]::Zero)} }
function Shortcut([int[]]$Modifiers,[int]$Key){foreach($keyCode in $Modifiers){[DetachProbe]::keybd_event($keyCode,0,0,[UIntPtr]::Zero)};[DetachProbe]::keybd_event($Key,0,0,[UIntPtr]::Zero);[DetachProbe]::keybd_event($Key,0,2,[UIntPtr]::Zero);foreach($keyCode in @($Modifiers|Sort-Object -Descending)){[DetachProbe]::keybd_event($keyCode,0,2,[UIntPtr]::Zero)}}
try {
 Invoke-InteractiveScenario $session 'Курсор и быстрый снимок всего экрана' 'Тест закроет рабочий стол учебным фоном, временно заменит буфер, проверит горячие клавиши и пробное уведомление.' {
  $attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
  $oldConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
  $configFile=Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json';$png=Join-Path $attempt 'screenshots'
  $preferences=@{autosave=$true;autosave_when='copy';save_directory=$png;include_cursor=$false;notify_copy=$false;hotkeys=@{capture=@{key=122;control=$true;alt=$true;shift=$false};capture_screen=@{key=119;control=$true;alt=$true;shift=$true}}}
  $trayWindow=[IntPtr]::Zero;$clipboardOriginal=$null;$clipboardOwnedSequence=[uint32]0;$locked=$false
  try {
   $clipboardOriginal=[QuickCaptureProbe]::BackupClipboard()
   Write-QuickSettings
   [DetachProbe]::StartFixture();[DetachProbe]::FinalFrame();[DetachProbe]::FixtureCursor()
   $screen=[Windows.Forms.SystemInformation]::VirtualScreen
   [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr](-1),$screen.Left,$screen.Top,$screen.Width,$screen.Height,0x50)
   if(-not [DetachProbe]::ActivateFixture()){throw 'Cannot focus synthetic fixture'}
   [DetachProbe]::Move(($screen.Left+800),($screen.Top+400));Start-Sleep -Milliseconds 150
   $tray=Start-InteractiveProcess -Session $session -FilePath $executablePath -PassThru
   Wait-Quick { [SettingsProbe]::Find($tray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'test tray'
   $trayWindow=[SettingsProbe]::Find($tray.Id,'ScreenTextTrayHost')
   $before=[QuickCaptureProbe]::GetClipboardSequenceNumber();Shortcut @(17,18,16) 119
   Wait-Quick { @(Get-ChildItem -LiteralPath $png -Filter '*.png' -ErrorAction SilentlyContinue).Count -eq 1 } 'quick capture without cursor'
   $without=@(Get-ChildItem -LiteralPath $png -Filter '*.png')[0].FullName
   Wait-Quick { [QuickCaptureProbe]::GetClipboardSequenceNumber() -ne $before -and [Windows.Forms.Clipboard]::ContainsImage() } 'image in clipboard'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   [QuickCaptureProbe]::ClipboardMatches($without,$screen.Width,$screen.Height)
   $preferences.include_cursor=$true;Write-QuickSettings
   $before=[QuickCaptureProbe]::GetClipboardSequenceNumber();Shortcut @(17,18,16) 119
   Wait-Quick { [QuickCaptureProbe]::GetClipboardSequenceNumber() -ne $before } 'quick capture with cursor'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   $with=@(Get-ChildItem -LiteralPath $png -Filter '*.png' | Sort-Object Name)[-1].FullName
   [QuickCaptureProbe]::ClipboardMatches($with,$screen.Width,$screen.Height)
   [QuickCaptureProbe]::CheckCursor($without,$with,$screen.Left,$screen.Top)
   [DetachProbe]::Move(($screen.Left+1),($screen.Top+1));Start-Sleep -Milliseconds 100
   $before=[QuickCaptureProbe]::GetClipboardSequenceNumber();Shortcut @(17,18,16) 119
   Wait-Quick { [QuickCaptureProbe]::GetClipboardSequenceNumber() -ne $before } 'cursor clipped at screen edge'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   $edge=@(Get-ChildItem -LiteralPath $png -Filter '*.png' | Sort-Object Name)[-1].FullName
   [QuickCaptureProbe]::CheckCursor($without,$edge,$screen.Left,$screen.Top)
   Write-Output 'Quick global shortcut: PNG equals clipboard at virtual desktop size; cursor pixels, hotspot and clipping: OK'
   $preferences.include_cursor=$false;$preferences.autosave_when='selection'
   $preferences.hotkeys.capture=@{key=123;control=$true;alt=$true;shift=$false}
   $preferences.hotkeys.capture_screen=@{key=123;control=$true;alt=$false;shift=$true};Write-QuickSettings
   $before=[QuickCaptureProbe]::GetClipboardSequenceNumber();Shortcut @(17,16) 123
   Wait-Quick { [QuickCaptureProbe]::GetClipboardSequenceNumber() -ne $before } 'Ctrl+Shift+F12 fallback with two F12 bindings'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   if(@(Get-ChildItem -LiteralPath $png -Filter '*.png').Count -ne 4){throw 'Quick capture did not honor selection autosave setting'}
   if(@(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--capture|--detach|--demo'}).Count){throw 'Quick capture opened an editor'}
   Shortcut @(17,18) 123
   Wait-Quick { $script:regularChild=Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--capture'} | Select-Object -First 1; $script:regularChild -and [DetachProbe]::Find($script:regularChild.ProcessId,$false) -ne [IntPtr]::Zero } 'regular capture alongside F12 quick binding'
   [DetachProbe]::Escape()
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--capture'}).Count -eq 0 } 'regular capture closed'
   Write-Output 'Independent F12 bindings and both autosave timings: OK'
   $preferences.autosave=$false;Write-QuickSettings
   $before=[QuickCaptureProbe]::GetClipboardSequenceNumber();Shortcut @(17,16) 123
   Wait-Quick { [QuickCaptureProbe]::GetClipboardSequenceNumber() -ne $before } 'quick copy without autosave'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   [QuickCaptureProbe]::ClipboardMatches($without,$screen.Width,$screen.Height)
   if(@(Get-ChildItem -LiteralPath $png -Filter '*.png').Count -ne 4){throw 'Disabled autosave still created a PNG'}
   # Demo clipboard failure stays in the editor; no success notification is emitted.
   [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr](-2),0,0,1040,620,0x50)
   $preferences.autosave=$false;$preferences.notify_copy=$false;Write-QuickSettings
   $demo=Start-InteractiveProcess -Session $session -FilePath $executablePath -ArgumentList '--demo' -PassThru
   Wait-Quick { [DetachProbe]::Find($demo.Id,$false) -ne [IntPtr]::Zero } 'demo copy error case'
   $canvas=[DetachProbe]::Find($demo.Id,$false);Start-Sleep -Milliseconds 300
   [void][DetachProbe]::SetForegroundWindow($canvas);[DetachProbe]::Escape();Start-Sleep -Milliseconds 100
   $locked=[QuickCaptureProbe]::OpenClipboard([DetachProbe]::FixtureWindow);if(-not $locked){throw 'Cannot lock test clipboard'}
   $before=[QuickCaptureProbe]::GetClipboardSequenceNumber();Shortcut @(17) 67;Start-Sleep -Milliseconds 350
   if($demo.HasExited -or [QuickCaptureProbe]::GetClipboardSequenceNumber() -ne $before){throw "Clipboard lock check: exited=$($demo.HasExited), before=$before, after=$([QuickCaptureProbe]::GetClipboardSequenceNumber()), owner=$([QuickCaptureProbe]::GetOpenClipboardWindow()), fixture=$([DetachProbe]::FixtureWindow)"}
   [void][QuickCaptureProbe]::CloseClipboard();$locked=$false
   Shortcut @(17) 67
   Wait-Quick {$demo.HasExited} 'copy succeeds once clipboard is available'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   Write-Output 'Clipboard failure preserves editor; successful copy closes it: OK'
   $preferences.notify_copy=$true;Write-QuickSettings
   $demo=Start-InteractiveProcess -Session $session -FilePath $executablePath -ArgumentList '--demo' -PassThru
   Wait-Quick { [DetachProbe]::Find($demo.Id,$false) -ne [IntPtr]::Zero } 'notification demo'
   $canvas=[DetachProbe]::Find($demo.Id,$false);Start-Sleep -Milliseconds 300
   [void][DetachProbe]::SetForegroundWindow($canvas);[DetachProbe]::Escape();Start-Sleep -Milliseconds 100
   Shortcut @(17) 67;Wait-Quick {$demo.HasExited} 'copy with notification enabled'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   Wait-Quick { [SettingsProbe]::IsWindowVisible([SettingsProbe]::Find($tray.Id,'FastShotCopyNotification')) } 'copy notification visible'
   $noticeWindow=[SettingsProbe]::Find($tray.Id,'FastShotCopyNotification')
   $noticeStyle=[SettingsProbe]::GetWindowLongPtrW($noticeWindow,-20).ToInt64()
   if(($noticeStyle -band 0x8000020) -ne 0x8000020 -or [SettingsProbe]::GetForegroundWindow() -eq $noticeWindow){throw 'Copy notification activates or intercepts clicks'}
   $notice=$false;$deadline=[DateTime]::UtcNow.AddSeconds(2)
   do{$session.RequireActive();$notice=[QuickCaptureProbe]::CopyNotificationVisible();if($notice){break};Start-Sleep -Milliseconds 100}while([DateTime]::UtcNow -lt $deadline)
   if(-not $notice){throw 'Copy acknowledgement text was not visible'}
   # A quick screenshot taken while the acknowledgement is visible must remain clean.
   [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr](-1),$screen.Left,$screen.Top,$screen.Width,$screen.Height,0x50)
   if(-not [DetachProbe]::ActivateFixture()){throw 'Cannot reactivate fixture for clean notification capture'}
   [void][DetachProbe]::SetWindowPos($noticeWindow,[IntPtr](-1),0,0,0,0,0x13)
   $affinity=[uint32]0
   if(-not [QuickCaptureProbe]::GetWindowDisplayAffinity($noticeWindow,[ref]$affinity) -or $affinity -ne 0x11){throw 'Notification is not excluded from capture'}
   $noticeBounds=New-Object SettingsProbe+RECT
   [void][SettingsProbe]::GetWindowRect($noticeWindow,[ref]$noticeBounds)
   $hit=[QuickCaptureProbe]::WindowFromPoint([Drawing.Point]::new(($noticeBounds.Left+20),($noticeBounds.Top+20)))
   if($hit -eq $noticeWindow -or [QuickCaptureProbe]::GetAncestor($hit,2) -eq $noticeWindow){throw 'Notification intercepts pointer hit testing'}
   $before=[QuickCaptureProbe]::GetClipboardSequenceNumber();Shortcut @(17,16) 123
   Wait-Quick { [QuickCaptureProbe]::GetClipboardSequenceNumber() -ne $before } 'quick capture with previous notification visible'
   Wait-Quick { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($tray.Id)" | Where-Object {$_.CommandLine -match '--quick-capture'}).Count -eq 0 } 'quick writer finished'
   $clipboardOwnedSequence=[QuickCaptureProbe]::GetClipboardSequenceNumber()
   [QuickCaptureProbe]::ClipboardMatches($without,$screen.Width,$screen.Height)
   Wait-Quick { -not [SettingsProbe]::IsWindowVisible($noticeWindow) } 'copy notification hides automatically'
   $quietState=0;[void][QuickCaptureProbe]::SHQueryUserNotificationState([ref]$quietState)
   [pscustomobject]@{virtual_screen=$screen;cursor_pixels='passed';edge_cursor='passed';clipboard_equals_png='passed';two_f12_bindings='passed';clipboard_failure='passed';notification_visible=$notice;windows_notification_state=$quietState;notification_diagnostics=@([QuickCaptureProbe]::NotificationDiagnostics)} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
   Write-Output "Notification observation: visible=$notice, Windows state=$quietState; artifacts=$attempt"
  } finally {
   if($locked){[void][QuickCaptureProbe]::CloseClipboard()}
   $session.CleanupAttemptProcesses();[DetachProbe]::StopFixture()
   if($clipboardOriginal -and $clipboardOwnedSequence -ne 0 -and [QuickCaptureProbe]::GetClipboardSequenceNumber() -eq $clipboardOwnedSequence){[Windows.Forms.Clipboard]::SetDataObject($clipboardOriginal,$true)}
   $env:FASTSHOT_CONFIG_DIR=$oldConfig
  }
 }
} finally {$session.Dispose();Save-InteractiveTestReport $session}
