param([string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object {$_.CommandLine -match '--capture|--demo|--detach|--settings'}).Count){throw 'Leave existing FastShot windows untouched'}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
foreach($file in @('verify-detach.ps1','verify-settings.ps1')) {
 $source=[IO.File]::ReadAllText((Join-Path $PSScriptRoot $file))
 $match=[regex]::Match($source,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
 Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $match.Groups[1].Value
}
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$session=New-InteractiveTestSession
Connect-InteractiveInputGuard $session ([DetachProbe])
Connect-InteractiveInputGuard $session ([SettingsProbe])
$output=Join-Path $PSScriptRoot ('..\artifacts\editor-fixes\'+[Guid]::NewGuid().ToString('N'))
$binary=[IO.Path]::GetFullPath($Executable)
function Wait-Editor([scriptblock]$Condition,[string]$Description){$deadline=[DateTime]::UtcNow.AddSeconds(12);do{$session.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 40}while([DateTime]::UtcNow -lt $deadline);throw "Timed out: $Description"}
function Palette-Height { $bounds=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($palette,[ref]$bounds);return $bounds.Bottom-$bounds.Top }
function Shortcut([int]$Key){[DetachProbe]::keybd_event(17,0,0,[UIntPtr]::Zero);[DetachProbe]::keybd_event($Key,0,0,[UIntPtr]::Zero);[DetachProbe]::keybd_event($Key,0,2,[UIntPtr]::Zero);[DetachProbe]::keybd_event(17,0,2,[UIntPtr]::Zero)}
try {
 Invoke-InteractiveScenario $session 'Автозапуск, Esc палитры и размер области OCR' 'Один учебный сценарий. Проверка автозапуска временно изменит запись FastShot в Windows и восстановит её.' {
  $attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
  $oldConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config'
  $config=Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json';$png=Join-Path $attempt 'screenshots'
  $runKey=[Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
  $hadStartup=$runKey.GetValueNames() -contains 'FastShot'
  $oldStartup=$runKey.GetValue('FastShot',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
  $oldKind=if($hadStartup){$runKey.GetValueKind('FastShot')}else{$null}
  try {
   $tray=Start-InteractiveProcess -Session $session -FilePath $binary -PassThru
   Wait-Editor { (Test-Path -LiteralPath $config) -and [SettingsProbe]::Find($tray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'first launch initialized'
   $preferences=Get-Content -LiteralPath $config -Raw -Encoding UTF8|ConvertFrom-Json
   if(-not $preferences.autostart -or $runKey.GetValue('FastShot') -ne ('"'+$binary+'"')){throw 'First launch did not enable actual Windows autostart'}
   [void][SettingsProbe]::PostMessageW([SettingsProbe]::Find($tray.Id,'ScreenTextTrayHost'),0x10,[IntPtr]::Zero,[IntPtr]::Zero)
   if(-not $tray.WaitForExit(5000)){throw 'First tray did not close'}
   $preferences.autostart=$false;$preferences.autosave=$true;$preferences.save_directory=$png;$preferences.notify_copy=$false
   [IO.File]::WriteAllText($config,($preferences|ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false))
   $runKey.DeleteValue('FastShot',$false)
   $tray=Start-InteractiveProcess -Session $session -FilePath $binary -PassThru
   Wait-Editor { [SettingsProbe]::Find($tray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'second launch'
   if($runKey.GetValueNames() -contains 'FastShot'){throw 'Restart overrode saved autostart opt-out'}
   Write-Output 'First launch registers Windows autostart; saved opt-out survives restart: OK'
   $demo=Start-InteractiveProcess -Session $session -FilePath $binary -ArgumentList '--demo' -PassThru
   Wait-Editor { [DetachProbe]::IsWindowVisible([DetachProbe]::Find($demo.Id,$false)) -and [DetachProbe]::Find($demo.Id,$true) -ne [IntPtr]::Zero } 'synthetic editor'
   $canvas=[DetachProbe]::Find($demo.Id,$false);$palette=[DetachProbe]::Find($demo.Id,$true)
   [DetachProbe]::keybd_event(18,0,0,[UIntPtr]::Zero);[DetachProbe]::keybd_event(18,0,2,[UIntPtr]::Zero)
   if(-not [DetachProbe]::SetForegroundWindow($canvas)){throw 'Cannot focus test editor'}
   [DetachProbe]::Escape();Start-Sleep -Milliseconds 120
   [DetachProbe]::PaletteClick($palette,39,15)
   $penPoint=[DetachProbe]::PalettePoint($palette,39,15)
   Wait-Editor { $point=[DetachProbe]::PalettePoint($palette,39,15);$pixel=[DetachProbe]::Pixel($point.X,$point.Y);$pixel.R -eq 208 -and $pixel.G -eq 219 -and $pixel.B -eq 238 } 'Pen selected'
   [DetachProbe]::PaletteClick($palette,183,15)
   Wait-Editor { (Palette-Height) -gt 200 } 'color picker expanded'
   [DetachProbe]::Escape()
   Wait-Editor { (Palette-Height) -lt 200 } 'color picker closed'
   $point=[DetachProbe]::PalettePoint($palette,39,15);$pixel=[DetachProbe]::Pixel($point.X,$point.Y)
   if($demo.HasExited -or $pixel.R -ne 208 -or $pixel.G -ne 219 -or $pixel.B -ne 238){throw 'Escape reset the Pen tool when closing the color picker'}
   [DetachProbe]::Drag(600,180,660,180)
   Wait-Editor { $pixel=[DetachProbe]::Pixel(630,180);$pixel.R -gt 220 -and $pixel.G -lt 80 -and $pixel.B -lt 100 } 'Pen still draws after closing color picker'
   Write-Output 'Escape closes the color picker and preserves the Pen tool: OK'
   Shortcut 79
   Wait-Editor { (Palette-Height) -gt 140 } 'OCR opened'
   [DetachProbe]::Drag(900,535,900,350)
   Wait-Editor { [DetachProbe]::Pixel(200,400).R -lt 180 } 'OCR region resized'
   if((Palette-Height) -lt 140){throw 'Resizing closed OCR'}
   Shortcut 83
   Wait-Editor { $demo.HasExited } 'resized OCR screenshot saved'
   $files=@(Get-ChildItem -LiteralPath $png -Filter '*.png')
   if($files.Count -ne 1){throw 'Expected one saved screenshot'}
   $image=[Drawing.Image]::FromFile($files[0].FullName)
   try {if($image.Width -ne 810 -or $image.Height -ne 250){throw "Crop resize differs: $($image.Width)x$($image.Height)"}}finally{$image.Dispose()}
   [pscustomobject]@{autostart_first_launch='passed';autostart_saved_opt_out='passed';escape_preserves_tool='passed';ocr_stays_open='passed';saved_crop=@(810,250)}|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
   Write-Output "OCR remains open while resizing; saved crop is 810x250: OK; $attempt"
  } finally {
   $session.CleanupAttemptProcesses()
   if($hadStartup){$runKey.SetValue('FastShot',$oldStartup,$oldKind)}else{$runKey.DeleteValue('FastShot',$false)}
   $runKey.Dispose();$env:FASTSHOT_CONFIG_DIR=$oldConfig
  }
 }
} finally {$session.Dispose();Save-InteractiveTestReport $session}
