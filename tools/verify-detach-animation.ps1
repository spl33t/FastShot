param(
 [string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'),
 [switch]$DiagnoseOcclusion
)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object {$_.CommandLine -match '--capture|--demo|--detach|--settings'}).Count){throw 'Leave existing FastShot windows untouched'}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$source=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
$match=[regex]::Match($source,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $match.Groups[1].Value
Add-Type -TypeDefinition @'
using System;using System.Text;using System.Runtime.InteropServices;
public static class AnimationProbe {
 delegate bool Callback(IntPtr window,IntPtr data);
 [DllImport("user32.dll")]static extern bool EnumWindows(Callback callback,IntPtr data);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowTextW(IntPtr window,StringBuilder title,int count);
 [DllImport("user32.dll",EntryPoint="GetWindowLongPtrW")]static extern IntPtr GetStyle(IntPtr window,int index);
 [DllImport("user32.dll",EntryPoint="SetWindowLongPtrW")]static extern IntPtr SetStyle(IntPtr window,int index,IntPtr style);
 public static string Title(IntPtr window){var text=new StringBuilder(512);GetWindowTextW(window,text,512);return text.ToString();}
 public static IntPtr Find(int process){IntPtr found=IntPtr.Zero;EnumWindows((window,data)=>{uint owner;GetWindowThreadProcessId(window,out owner);if(owner==process&&Title(window).StartsWith("FastShot live animation fixture")){found=window;return false;}return true;},IntPtr.Zero);return found;}
 public static void MarkToolWindow(IntPtr window){SetStyle(window,-20,new IntPtr(GetStyle(window,-20).ToInt64()|0x80));}
}
'@
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$browser='C:\Program Files\Google\Chrome\Application\chrome.exe'
if(-not (Test-Path -LiteralPath $browser)){throw 'Google Chrome was not found'}
$binary=[IO.Path]::GetFullPath($Executable)
$output=Join-Path $PSScriptRoot ('..\artifacts\detach-animation\'+[Guid]::NewGuid().ToString('N'))
$session=New-InteractiveTestSession
Connect-InteractiveInputGuard $session ([DetachProbe])
function Wait-Animation([scriptblock]$Condition,[string]$Description){$deadline=[DateTime]::UtcNow.AddSeconds(15);do{$session.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 40}while([DateTime]::UtcNow -lt $deadline);throw "Timed out: $Description"}
function Tool-Is-Selected([int]$Center) {
 $point=[DetachProbe]::PalettePoint($palette,$Center-8,7);$pixel=[DetachProbe]::Pixel($point.X,$point.Y)
 return [Math]::Abs($pixel.R-208) -le 2 -and [Math]::Abs($pixel.G-219) -le 2 -and [Math]::Abs($pixel.B-238) -le 2
}
function Observe-Animation {
 $titles=New-Object 'Collections.Generic.HashSet[string]';$pixels=New-Object 'Collections.Generic.HashSet[int]';$videoPixels=New-Object 'Collections.Generic.HashSet[int]'
 $deadline=[DateTime]::UtcNow.AddMilliseconds(1200)
 do {
  $session.RequireActive();[void]$titles.Add([AnimationProbe]::Title($page))
  [void]$pixels.Add([DetachProbe]::Pixel(350,200).ToArgb());[void]$videoPixels.Add([DetachProbe]::Pixel(750,200).ToArgb());Start-Sleep -Milliseconds 40
 }while([DateTime]::UtcNow -lt $deadline)
 return [pscustomobject]@{frames=$titles.Count;colors=$pixels.Count;video_colors=$videoPixels.Count;style=[DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64()}
}
try {
 Invoke-InteractiveScenario $session 'Detach: видео и анимация под инструментами' 'Откроется отдельная тестовая страница Chrome в гостевом режиме. Проверка не использует ваши вкладки или профиль браузера.' {
  $attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
  $oldConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
  [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),'{}',[Text.UTF8Encoding]::new($false))
  $html=Join-Path $attempt 'animation.html'
  [IO.File]::WriteAllText($html,@'
<!doctype html><meta charset="utf-8"><title>FastShot live animation fixture</title>
<style>body{margin:0;background:#f0f5fb;font:24px sans-serif}#block{position:fixed;inset:0 50% 0 0;background:#146ed2}video{position:fixed;inset:0 0 0 50%;width:50%;height:100%;object-fit:fill}p{position:fixed;left:40px;top:80px;color:white}</style>
<div id="block"></div><video id="video" autoplay muted playsinline></video><p>FastShot live animation fixture</p>
<script>const source=document.createElement('canvas');source.width=source.height=2;const paint=source.getContext('2d');const video=document.getElementById('video');video.srcObject=source.captureStream(30);let frames=0;function tick(t){const color=Math.floor(t/150)%2?'#146ed2':'#aa1ea0';document.getElementById('block').style.background=color;paint.fillStyle=color;paint.fillRect(0,0,2,2);document.title='FastShot live animation fixture '+(++frames);requestAnimationFrame(tick)}requestAnimationFrame(tick)</script>
'@,[Text.UTF8Encoding]::new($false))
  try {
   $edgeArguments=@(('--user-data-dir='+(Join-Path $attempt 'browser-profile')),('--app='+([Uri]$html).AbsoluteUri),'--guest','--no-first-run','--no-default-browser-check','--disable-extensions','--disable-background-networking','--disable-component-update','--window-position=0,0','--window-size=1040,620')
   $edge=Start-InteractiveProcess -Session $session -FilePath $browser -ArgumentList $edgeArguments -PassThru
   Wait-Animation { [AnimationProbe]::Find($edge.Id) -ne [IntPtr]::Zero } 'isolated animation page'
   $page=[AnimationProbe]::Find($edge.Id)
   if(-not [DetachProbe]::SetWindowPos($page,[IntPtr](-1),0,0,1040,620,0x40)){throw 'Cannot show the owned browser fixture above unrelated windows'}
   [void][DetachProbe]::SetForegroundWindow($page)
   $app=Start-InteractiveProcess -Session $session -FilePath $binary -ArgumentList '--detach' -PassThru
   Wait-Animation { [DetachProbe]::Find($app.Id,$true) -ne [IntPtr]::Zero } 'live palette'
   $canvas=[DetachProbe]::Find($app.Id,$false);$palette=[DetachProbe]::Find($app.Id,$true)
   Wait-Animation { ([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -ne 0 } 'native cursor mode'
   $results=[ordered]@{};$results.pointer=Observe-Animation
   $results|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
   [DetachProbe]::Screenshot((Join-Path $attempt 'pointer.png'))
   if($results.pointer.frames -lt 3 -or $results.pointer.colors -lt 2 -or $results.pointer.video_colors -lt 2){throw 'The browser animation and video did not start in cursor mode'}
   [DetachProbe]::PaletteClick($palette,61,15)
   Wait-Animation { ([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -eq 0 -and (Tool-Is-Selected 61) } 'Pen is painted and receives drawing input'
   # Allow the browser's native occlusion tracker to observe the new window state.
   $null=Observe-Animation
   $results.pen=Observe-Animation
   Write-Output ($results|ConvertTo-Json -Compress -Depth 4)
   if($DiagnoseOcclusion){
    [AnimationProbe]::MarkToolWindow($canvas)
    [void][DetachProbe]::SetWindowPos($canvas,[IntPtr]::Zero,0,0,0,0,0x37)
    $null=Observe-Animation;$results.tool_window_experiment=Observe-Animation
    $results|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
    if($results.pen.frames -gt 2){throw 'The reported freeze was not reproduced with Pen'}
    if($results.tool_window_experiment.frames -lt 3 -or $results.tool_window_experiment.colors -lt 2 -or $results.tool_window_experiment.video_colors -lt 2){throw 'Tool-window classification did not restore the browser animation and video'}
    Write-Output "Freeze reproduced; tool-window classification restores animation: $attempt"
   }else{
    if($results.pen.frames -lt 3 -or $results.pen.colors -lt 2 -or $results.pen.video_colors -lt 2){throw 'Browser animation or video freezes while Pen is selected'}
    foreach($tool in @(@('Move',38),@('Line',84),@('Arrow',107),@('Rectangle',130),@('Highlighter',153),@('Text',176))){
     [DetachProbe]::PaletteClick($palette,[int]$tool[1],15)
     Wait-Animation { Tool-Is-Selected ([int]$tool[1]) } "$($tool[0]) is painted"
     $null=Observe-Animation;$measurement=Observe-Animation;$results[[string]$tool[0]]=$measurement
     if($measurement.frames -lt 3 -or $measurement.colors -lt 2 -or $measurement.video_colors -lt 2){throw "Browser animation or video freezes with $($tool[0])"}
     if(($measurement.style -band 0x80) -eq 0){throw "Tool-window classification was lost with $($tool[0])"}
    }
    [DetachProbe]::PaletteClick($palette,61,15)
    Wait-Animation { Tool-Is-Selected 61 } 'Pen is painted before drawing'
    [DetachProbe]::Drag(500,450,620,450)
    Wait-Animation { $pixel=[DetachProbe]::Pixel(560,450);$pixel.R -ge 230 -and $pixel.G -lt 70 -and $pixel.B -lt 90 } 'Pen paints above the live browser'
    $results.after_drawing=Observe-Animation
    if($results.after_drawing.frames -lt 3 -or $results.after_drawing.colors -lt 2 -or $results.after_drawing.video_colors -lt 2){throw 'Browser animation or video freezes after drawing'}
    $results|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
    Write-Output "Browser animation remains live with every drawing tool: $attempt"
   }
  }finally{$session.CleanupAttemptProcesses();$env:FASTSHOT_CONFIG_DIR=$oldConfig}
 }
}finally{$session.Dispose();Save-InteractiveTestReport $session}
