param([string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object {$_.CommandLine -match '--capture|--demo|--detach|--settings'}).Count){throw 'Leave existing FastShot windows untouched'}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$source=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
$match=[regex]::Match($source,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $match.Groups[1].Value
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
public static class DetachToolsPixels {
 public static Rectangle RedBounds(){
  using(var image=new Bitmap(1040,620)){
   using(var graphics=Graphics.FromImage(image))graphics.CopyFromScreen(0,0,0,0,image.Size);
   int left=1040,top=620,right=0,bottom=0;
   for(int y=180;y<440;y++)for(int x=300;x<1000;x++){
    var color=image.GetPixel(x,y);
    if(color.R>220&&color.G<80&&color.B<100){left=Math.Min(left,x);top=Math.Min(top,y);right=Math.Max(right,x+1);bottom=Math.Max(bottom,y+1);}
   }
   if(right<=left||bottom<=top)throw new Exception("No red note found on the live canvas");
   return Rectangle.FromLTRB(left,top,right,bottom);
  }
 }
}
'@
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$session=New-InteractiveTestSession
Connect-InteractiveInputGuard $session ([DetachProbe])
$output=Join-Path $PSScriptRoot ('..\artifacts\detach-tools\'+[Guid]::NewGuid().ToString('N'))
$binary=[IO.Path]::GetFullPath($Executable)
function Wait-Tools([scriptblock]$Condition,[string]$Description){$deadline=[DateTime]::UtcNow.AddSeconds(12);do{$session.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 40}while([DateTime]::UtcNow -lt $deadline);[DetachProbe]::Screenshot((Join-Path $attempt 'failed.png'));$point=[DetachProbe]::PalettePoint($palette,30,7);$pixel=[DetachProbe]::Pixel($point.X,$point.Y);throw "Timed out: $Description; passthrough=$(Is-Passthrough); height=$(Palette-Height); probe=$point; pixel=$pixel"}
function Is-Passthrough { return ([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -ne 0 }
function Palette-Height { $bounds=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($palette,[ref]$bounds);return $bounds.Bottom-$bounds.Top }
function Tool-Is-Selected([int]$X) {
 $point=[DetachProbe]::PalettePoint($palette,$X,7);$pixel=[DetachProbe]::Pixel($point.X,$point.Y)
 # Native compositing can round the selected tint by one RGB level.
 return [Math]::Abs($pixel.R-208) -le 2 -and [Math]::Abs($pixel.G-219) -le 2 -and [Math]::Abs($pixel.B-238) -le 2
}
function Move-Is-Selected { return Tool-Is-Selected 30 }
try {
 Invoke-InteractiveScenario $session 'Detach: перемещение надписей и управление окнами' 'Короткая проверка Drag, отдельного указателя и возврата в Attach.' {
  $attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));$config=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($config)
  $oldConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=$config;$png=Join-Path $attempt 'screenshots'
  [IO.File]::WriteAllText((Join-Path $config 'settings.json'),(@{autostart=$false;autosave=$true;save_directory=$png;notify_copy=$false}|ConvertTo-Json),[Text.UTF8Encoding]::new($false))
  try {
   [DetachProbe]::StartFixture()
   $demo=Start-InteractiveProcess -Session $session -FilePath $binary -ArgumentList '--demo' -WindowStyle Hidden -PassThru
   Wait-Tools { [DetachProbe]::IsWindowVisible([DetachProbe]::Find($demo.Id,$false)) -and [DetachProbe]::Find($demo.Id,$true) -ne [IntPtr]::Zero } 'synthetic editor'
   $canvas=[DetachProbe]::Find($demo.Id,$false);$palette=[DetachProbe]::Find($demo.Id,$true)
   [DetachProbe]::Escape();Start-Sleep -Milliseconds 150
   [DetachProbe]::PaletteClick($palette,15,39)
   Wait-Tools { Is-Passthrough } 'Pointer is selected on entering Detach'
   # Keep the palette below the note scan, using a calibrated native drag.
   [DetachProbe]::DragWindow($palette,245,15,40,500)
   Wait-Tools { $bounds=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($palette,[ref]$bounds);[Math]::Abs($bounds.Left-40) -le 2 -and [Math]::Abs($bounds.Top-500) -le 2 } 'palette moved below the note scan'
   [DetachProbe]::PaletteClick($palette,38,15)
   Wait-Tools { -not (Is-Passthrough) -and (Move-Is-Selected) } 'Move is painted and receives editor input'
   $compactHeight=Palette-Height
   [DetachProbe]::Move(200,460)
   $before=[DetachToolsPixels]::RedBounds()
   [DetachProbe]::Drag(440,370,540,310)
   [DetachProbe]::Move(200,460)
   $after=[DetachToolsPixels]::RedBounds()
   if($after.X-$before.X -ne 100 -or $after.Y-$before.Y -ne -60 -or $after.Size -ne $before.Size){throw "Note drag differs from the pointer delta: $before -> $after"}
   [DetachProbe]::Screenshot((Join-Path $attempt 'dragged-note.png'))
   [DetachProbe]::Click(540,310);[DetachProbe]::Click(540,310)
   Wait-Tools { (Palette-Height) -gt $compactHeight } 'double-click opens the note editor'
   [DetachProbe]::Screenshot((Join-Path $attempt 'editing-note.png'))
   Wait-Tools { [DetachProbe]::MouseCapture($canvas) -eq [IntPtr]::Zero } 'note click has released native mouse capture'
   [DetachProbe]::Escape()
   Wait-Tools { (Is-Passthrough) -and (Tool-Is-Selected 7) -and (Palette-Height) -eq $compactHeight } 'Escape from Move paints Pointer and closes note editing'
   $clickPoint=[DetachProbe]::PalettePoint($palette,38,15)
   $clickRect=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($palette,[ref]$clickRect)
   $captureBefore=[DetachProbe]::MouseCapture($canvas)
   [DetachProbe]::PaletteClick($palette,38,15)
   $afterRect=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($palette,[ref]$afterRect)
   [pscustomobject]@{point=@($clickPoint.X,$clickPoint.Y);before=$clickRect;after=$afterRect;cursor=[DetachProbe]::Cursor().Position;captureBefore=$captureBefore.ToInt64();captureAfter=[DetachProbe]::MouseCapture($canvas).ToInt64();windowAtPoint=[DetachProbe]::WindowAt($clickPoint.X,$clickPoint.Y).ToInt64();palette=$palette.ToInt64()}|ConvertTo-Json -Depth 3|Set-Content -LiteralPath (Join-Path $attempt 'click-trace.json') -Encoding UTF8
   Wait-Tools { -not (Is-Passthrough) -and (Move-Is-Selected) -and (Palette-Height) -eq $compactHeight } 'Move restores editor input with note editing closed'
   [DetachProbe]::Click(130,92)
   if([DetachProbe]::Clicks -ne 0){throw 'Move delivered a canvas click to the underlying app'}
   [DetachProbe]::PaletteClick($palette,61,15)
   Wait-Tools { Tool-Is-Selected 53 } 'Pen is painted before Escape'
   [DetachProbe]::Escape()
   Wait-Tools { Move-Is-Selected } 'Escape from Pen selects Move'
   if(Is-Passthrough){throw 'Escape from Pen skipped Move'}
   [DetachProbe]::Escape()
   Wait-Tools { Is-Passthrough } 'second Escape selects Pointer'
   [DetachProbe]::Click(130,92)
   Wait-Tools { [DetachProbe]::Clicks -eq 1 } 'underlying button receives the click'
   [DetachProbe]::Escape()
   Wait-Tools { [DetachProbe]::Escapes -eq 1 } 'Escape reaches the underlying app'
   [DetachProbe]::DragWindow([DetachProbe]::FixtureWindow,400,16,50,40)
   $fixture=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect([DetachProbe]::FixtureWindow,[ref]$fixture)
   if([Math]::Abs($fixture.Left-50) -gt 2 -or [Math]::Abs($fixture.Top-40) -gt 2){throw 'Pointer did not drag the underlying window to the calibrated position'}
   [DetachProbe]::PaletteClick($palette,38,15)
   Wait-Tools { -not (Is-Passthrough) } 'Move restores editor input'
   [DetachProbe]::PaletteClick($palette,15,15)
   Wait-Tools { Is-Passthrough } 'Pointer selected before Attach'
   [DetachProbe]::PaletteClick($palette,15,39)
   Wait-Tools { -not (Is-Passthrough) -and [DetachProbe]::Pixel(60,300).R -lt 180 } 'Attach paints the restored frame and restores editor input'
   [DetachProbe]::PaletteClick($palette,139,43)
   Wait-Tools { $demo.HasExited } 'restored crop saved'
   $files=@(Get-ChildItem -LiteralPath $png -Filter '*.png')
   if($files.Count -ne 1){throw 'Expected one saved screenshot'}
   $image=[Drawing.Image]::FromFile($files[0].FullName)
   try {if($image.Width -ne 810 -or $image.Height -ne 435){throw 'Attach did not restore the previous crop'}}finally{$image.Dispose()}
   [pscustomobject]@{drag_delta=@(100,-60);double_click_edit='passed';default_pointer='passed';escape_route='Pen -> Move -> Pointer';window_drag=@(50,40);attach_crop=@(810,435)}|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
   Write-Output "Detach Drag, note editing, separate native Pointer and Attach: OK; $attempt"
  } finally {$session.CleanupAttemptProcesses();[DetachProbe]::StopFixture();$env:FASTSHOT_CONFIG_DIR=$oldConfig}
 }
} finally {$session.Dispose();Save-InteractiveTestReport $session}
