param([string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'),[ValidateSet('all','export','controls','mouse','escape')][string]$Scenario='all')
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$probeSource=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
$probeMatch=[regex]::Match($probeSource,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $probeMatch.Groups[1].Value
Add-Type -ReferencedAssemblies System.Drawing,System -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class VideoReadProbe {
 delegate bool WindowCallback(IntPtr window,IntPtr parameter);
 [DllImport("user32.dll")] static extern bool EnumWindows(WindowCallback callback,IntPtr parameter);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr window,System.Text.StringBuilder name,int length);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window,System.Text.StringBuilder name,int length);
 [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr window,int id);
 public static IntPtr FindClass(uint wanted,string expected){IntPtr found=IntPtr.Zero;EnumWindows((window,parameter)=>{uint process;GetWindowThreadProcessId(window,out process);var name=new System.Text.StringBuilder(128);GetClassNameW(window,name,128);if(process==wanted&&name.ToString()==expected){found=window;return false;}return true;},IntPtr.Zero);return found;}
 public static string NoticeMessage(IntPtr window){var text=new System.Text.StringBuilder(2048);GetWindowTextW(GetDlgItem(window,2),text,text.Capacity);return text.ToString();}
 public static IntPtr Child(IntPtr window,int id){return GetDlgItem(window,id);}
 [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll",EntryPoint="SendMessageW",CharSet=CharSet.Unicode)] static extern IntPtr SendMessageText(IntPtr window,uint message,IntPtr wp,System.Text.StringBuilder text);
 [StructLayout(LayoutKind.Sequential)] struct Notice {public IntPtr Window;public UIntPtr Id;public int Code;}
 public static IntPtr Settings(uint wanted){IntPtr found=IntPtr.Zero;EnumWindows((window,parameter)=>{uint process;GetWindowThreadProcessId(window,out process);if(process==wanted){var name=new System.Text.StringBuilder(128);GetClassNameW(window,name,128);if(name.ToString()=="FastShotSettings"){found=window;return false;}}return true;},IntPtr.Zero);return found;}
 public static void ShowVideoSettings(IntPtr window){var tabs=GetDlgItem(window,30);SendMessageW(tabs,0x130c,new IntPtr(3),IntPtr.Zero);var notice=new Notice{Window=tabs,Id=new UIntPtr(30),Code=-551};var data=Marshal.AllocHGlobal(Marshal.SizeOf(typeof(Notice)));try{Marshal.StructureToPtr(notice,data,false);SendMessageW(window,0x4e,new IntPtr(30),data);}finally{Marshal.FreeHGlobal(data);}}
 public static int MicrophoneCount(IntPtr window){return SendMessageW(GetDlgItem(window,52),0x146,IntPtr.Zero,IntPtr.Zero).ToInt32();}
 public static string SelectedMicrophone(IntPtr window){var combo=GetDlgItem(window,52);var index=SendMessageW(combo,0x147,IntPtr.Zero,IntPtr.Zero);var text=new System.Text.StringBuilder(512);SendMessageText(combo,0x148,index,text);return text.ToString();}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr GetPropW(IntPtr window,string name);
 public static int State(IntPtr window){return GetPropW(window,"FastShot.Recording.State").ToInt32();}
 [StructLayout(LayoutKind.Sequential)] struct Rect {public int Left,Top,Right,Bottom;}
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window,out Rect rect);
 public static string Bounds(IntPtr window){Rect r;GetWindowRect(window,out r);return string.Format("{0},{1}-{2},{3}",r.Left,r.Top,r.Right,r.Bottom);}
 public static int HintX(IntPtr window){Rect r;GetWindowRect(window,out r);return r.Left+20;}
 public static int HintY(IntPtr window){Rect r;GetWindowRect(window,out r);return r.Bottom+20;}
 [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window,uint flags);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
 public static string ForegroundClass(){var name=new System.Text.StringBuilder(128);GetClassNameW(GetForegroundWindow(),name,128);return name.ToString();}
 [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window,out Rect rect);
 [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
 public static int FullscreenX(IntPtr window){Rect r;GetClientRect(window,out r);return (int)Math.Round((r.Right-r.Left)*96.0/GetDpiForWindow(window)-15);}
 public static IntPtr SizeBar(uint wanted){IntPtr found=IntPtr.Zero;EnumWindows((window,parameter)=>{uint process;GetWindowThreadProcessId(window,out process);var title=new System.Text.StringBuilder(128);GetWindowTextW(window,title,128);if(process==wanted&&title.ToString()=="FastShot — Размер"){found=window;return false;}return true;},IntPtr.Zero);return found;}
 [DllImport("user32.dll")] public static extern bool GetWindowDisplayAffinity(IntPtr window,out uint affinity);
 public static uint Affinity(IntPtr window){uint value;if(!GetWindowDisplayAffinity(window,out value))throw new Exception("Cannot inspect recording exclusion");return value;}
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct Caps {public ushort Mid,Pid;public uint Version;[MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)]public string Name;public uint Formats;public ushort Channels,Reserved;public uint Support;}
 [StructLayout(LayoutKind.Sequential)] struct Format {public ushort Tag,Channels;public uint Rate,Bytes;public ushort Align,Bits,Extra;}
 [StructLayout(LayoutKind.Sequential)] struct Header {public IntPtr Data;public uint Length,Recorded;public UIntPtr User;public uint Flags,Loops;public IntPtr Next;public UIntPtr Reserved;}
 [DllImport("winmm.dll")] static extern uint waveOutGetNumDevs();
 [DllImport("winmm.dll",CharSet=CharSet.Unicode)] static extern uint waveOutGetDevCapsW(UIntPtr device,out Caps caps,uint size);
 [DllImport("winmm.dll")] static extern uint waveOutOpen(out IntPtr handle,uint device,ref Format format,IntPtr callback,IntPtr instance,uint flags);
 [DllImport("winmm.dll")] static extern uint waveOutPrepareHeader(IntPtr handle,IntPtr header,uint size);
 [DllImport("winmm.dll")] static extern uint waveOutWrite(IntPtr handle,IntPtr header,uint size);
 [DllImport("winmm.dll")] static extern uint waveOutReset(IntPtr handle);
 [DllImport("winmm.dll")] static extern uint waveOutUnprepareHeader(IntPtr handle,IntPtr header,uint size);
 [DllImport("winmm.dll")] static extern uint waveOutClose(IntPtr handle);
 static IntPtr toneHandle,toneData,toneHeader;
 public static bool StartCableTone(){
  StopCableTone();
  for(uint device=0;device<waveOutGetNumDevs();device++){
   Caps caps;if(waveOutGetDevCapsW(new UIntPtr(device),out caps,(uint)Marshal.SizeOf(typeof(Caps)))!=0||!caps.Name.StartsWith("CABLE Input",StringComparison.OrdinalIgnoreCase))continue;
   var format=new Format{Tag=1,Channels=2,Rate=48000,Bytes=192000,Align=4,Bits=16};
   if(waveOutOpen(out toneHandle,device,ref format,IntPtr.Zero,IntPtr.Zero,0)!=0)throw new Exception("Cannot open the test virtual microphone playback endpoint");
   var samples=new short[48000*2];for(int i=0;i<48000;i++){short value=(short)(Math.Sin(2*Math.PI*880*i/48000)*1200);samples[i*2]=value;samples[i*2+1]=value;}
   toneData=Marshal.AllocHGlobal(samples.Length*2);Marshal.Copy(samples,0,toneData,samples.Length);
   var header=new Header{Data=toneData,Length=(uint)(samples.Length*2),Flags=12,Loops=uint.MaxValue};
   toneHeader=Marshal.AllocHGlobal(Marshal.SizeOf(typeof(Header)));Marshal.StructureToPtr(header,toneHeader,false);
   if(waveOutPrepareHeader(toneHandle,toneHeader,(uint)Marshal.SizeOf(typeof(Header)))!=0||waveOutWrite(toneHandle,toneHeader,(uint)Marshal.SizeOf(typeof(Header)))!=0){StopCableTone();throw new Exception("Cannot play the test virtual microphone tone");}
   return true;
  }
  return false;
 }
 public static void StopCableTone(){if(toneHandle!=IntPtr.Zero){waveOutReset(toneHandle);if(toneHeader!=IntPtr.Zero)waveOutUnprepareHeader(toneHandle,toneHeader,(uint)Marshal.SizeOf(typeof(Header)));waveOutClose(toneHandle);toneHandle=IntPtr.Zero;}if(toneHeader!=IntPtr.Zero){Marshal.FreeHGlobal(toneHeader);toneHeader=IntPtr.Zero;}if(toneData!=IntPtr.Zero){Marshal.FreeHGlobal(toneData);toneData=IntPtr.Zero;}}
}
'@
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$binary=[IO.Path]::GetFullPath($Executable)
$ffprobe=(Get-Command ffprobe -ErrorAction Stop).Source
$ffmpeg=(Get-Command ffmpeg -ErrorAction Stop).Source
$python=(Get-Command python -ErrorAction Stop).Source
if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object {$_.CommandLine -match '--capture|--demo|--detach|--settings|--video'}).Count){throw 'Leave existing FastShot windows untouched; close the editor before running this test'}
$session=New-InteractiveTestSession
Connect-InteractiveInputGuard $session ([DetachProbe])
$output=Join-Path $PSScriptRoot '..\artifacts\video-tests'
function Wait-Video([scriptblock]$Condition,[string]$Description,[int]$Timeout=20){
 $deadline=[DateTime]::UtcNow.AddSeconds($Timeout)
 do{$session.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 40}while([DateTime]::UtcNow -lt $deadline)
 throw "Timed out: $Description"
}
function Delay-Video([int]$Milliseconds){$deadline=[DateTime]::UtcNow.AddMilliseconds($Milliseconds);do{$session.RequireActive();Start-Sleep -Milliseconds 30}while([DateTime]::UtcNow -lt $deadline)}
function Run-VideoUtility([string]$File,[string[]]$Arguments,[string]$Name){
 $stdout=Join-Path $attempt ($Name+'.out');$stderr=Join-Path $attempt ($Name+'.err')
 $process=Start-InteractiveProcess -Session $session -FilePath $File -ArgumentList $Arguments -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
 Wait-Video {$process.HasExited} $Name 30
 $process.WaitForExit()
 Wait-Video {try{$null=[IO.File]::ReadAllText($stdout);$null=[IO.File]::ReadAllText($stderr);return $true}catch [IO.IOException]{return $false}} ($Name+' output streams closed') 10
 if($process.ExitCode -ne 0){throw "$Name failed: $([IO.File]::ReadAllText($stderr))"}
 return $stdout
}
function Start-VideoEditor([string]$Format,[bool]$Microphone,[bool]$SystemAudio=$true,[bool]$HighlightClicks=$false){
 if(-not [DetachProbe]::ActivateFixture()){throw [FastShot.Testing.TestEnvironmentException]::new('The synthetic fixture could not become the foreground application',$null)}
 if($null -ne $microphoneId -and $microphoneId -isnot [string]){throw 'The selected microphone must be a single endpoint ID'}
 $preferences=@{autostart=$false;auto_update=$false;notify_copy=$false;autosave=$true;autosave_when='copy';save_directory=$saved;recording=@{format=$Format;system_audio=$SystemAudio;microphone=$Microphone;microphone_id=$microphoneId;include_cursor=$false;highlight_clicks=$HighlightClicks}}
 if($Scenario -eq 'controls'){$preferences.notify_copy=$true;$preferences.hotkeys=@{capture=@{key=122;control=$true;alt=$true;shift=$true};capture_screen=@{key=121;control=$true;alt=$true;shift=$true}}}
 [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),($preferences|ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
 $script:editor=Start-InteractiveProcess -Session $session -FilePath $binary -ArgumentList '--video' -RedirectStandardError (Join-Path $attempt ($Format+'-editor-trace.err')) -PassThru
 Wait-Video {$script:canvas=[DetachProbe]::Find($editor.Id,$false);$canvas -ne [IntPtr]::Zero -and [DetachProbe]::IsWindowVisible($canvas)} 'video selection overlay'
 [DetachProbe]::Approach(300,200)
 if([DetachProbe]::WindowAt(300,200) -ne $canvas){throw [FastShot.Testing.TestEnvironmentException]::new('The selection overlay is not the input target above the fixture',$null)}
 [DetachProbe]::Drag(300,200,800,450)
 Wait-Video {$script:palette=[DetachProbe]::Find($editor.Id,$true);$palette -ne [IntPtr]::Zero} 'video palette'
 Delay-Video 350
}
function Close-VideoEditor {
 if($null -ne $editor -and -not $editor.HasExited){[void][DetachProbe]::PostMessageW($canvas,0x10,[IntPtr]::Zero,[IntPtr]::Zero);Wait-Video {$editor.HasExited} 'editor closes after saving'}
}
function Check-SavedFileLink([string]$Path,[switch]$Notification,[string]$Name='saved-file-link'){
   $shell=New-Object -ComObject Shell.Application
   $explorerBefore=@($shell.Windows()|ForEach-Object {[VideoReadProbe]::GetAncestor([IntPtr]([long]$_.HWND),2).ToInt64()})
   [DetachProbe]::ScreenshotWindow($palette,(Join-Path $attempt 'saved-file-link-ui.png'))
   if($Notification){
    $notice=[VideoReadProbe]::FindClass($tray.Id,'FastShotCopyNotification')
    if($notice -eq [IntPtr]::Zero -or -not [DetachProbe]::IsWindowVisible($notice)){throw 'The file notification is not visible'}
    $noticeRect=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($notice,[ref]$noticeRect)
    [DetachProbe]::Approach(($noticeRect.Left+30),($noticeRect.Top+45))
    $target=[VideoReadProbe]::GetAncestor([DetachProbe]::WindowAt(($noticeRect.Left+30),($noticeRect.Top+45)),2)
    [pscustomobject]@{notice=$notice.ToInt64();target=$target.ToInt64();canvas=$canvas.ToInt64()}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt ($Name+'-target.json')) -Encoding UTF8
    if($target -ne $notice){throw 'The notification is covered by another window before its click'}
    [DetachProbe]::Click(($noticeRect.Left+30),($noticeRect.Top+45))
   }else{[DetachProbe]::PaletteClick($palette,50,120)}
   Wait-Video {
    try{
     $diagnostics=@()
     foreach($candidate in @($shell.Windows())){
      $candidateRoot=[VideoReadProbe]::GetAncestor([IntPtr]([long]$candidate.HWND),2)
      if($candidateRoot.ToInt64() -notin $explorerBefore){
       $script:openedExplorer=$candidate;$script:openedExplorerHandle=$candidateRoot
       $folder=$candidate.Document.Folder.Self.Path
       $focused=$candidate.Document.FocusedItem.Path
       $items=$candidate.Document.SelectedItems();$selected=@()
       for($index=0;$index -lt $items.Count;$index++){$selected+= $items.Item($index).Path}
       $diagnostics+=@{window=[long]$candidate.HWND;folder=$folder;focused=$focused;selected=$selected;selected_count=$items.Count}
       $diagnostics|ConvertTo-Json -Depth 5|Set-Content -LiteralPath (Join-Path $attempt 'explorer-diagnostic.json') -Encoding UTF8
       if($folder -eq $saved){return $focused -eq $Path -and @($selected|Where-Object {$_ -eq $Path}).Count -eq 1}
      }
     }
     if(-not $diagnostics.Count){'No new Shell window'|Set-Content -LiteralPath (Join-Path $attempt 'explorer-diagnostic.txt')}
    }catch{$_.Exception.Message|Set-Content -LiteralPath (Join-Path $attempt 'explorer-error.txt')}
    return $false
   } 'saved file link opens a new Explorer window with the recording selected and focused'
   if([VideoReadProbe]::GetForegroundWindow() -ne $script:openedExplorerHandle){throw 'The selected recording did not receive foreground focus in its new Explorer window'}
   [pscustomobject]@{file=$Path;window=$script:openedExplorerHandle.ToInt64();new_window=$true;focused_and_selected=$true}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt ($Name+'.json')) -Encoding UTF8
   [void][DetachProbe]::PostMessageW($script:openedExplorerHandle,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
   Wait-Video {-not [VideoReadProbe]::IsWindow($script:openedExplorerHandle)} 'test-created Explorer window closes'
   $script:openedExplorerHandle=[IntPtr]::Zero
}
function Video-Marker { return [Math]::Max(0.0,$recordClock.Elapsed.TotalSeconds-0.15) }
function Save-CurrentFrame([string]$Name,[int]$Width,[int]$Height,[int]$ExpectedState){
 $focusBefore=[VideoReadProbe]::GetForegroundWindow();[uint32]$ownerBefore=0
 [void][DetachProbe]::GetWindowThreadProcessId($focusBefore,[ref]$ownerBefore)
 if($ownerBefore -ne $editor.Id){throw [FastShot.Testing.TestEnvironmentException]::new('Editor input focus was not established before saving',$null)}
 $beforePng=@(Get-ChildItem -LiteralPath $saved -Filter '*.png' -ErrorAction SilentlyContinue|Select-Object -ExpandProperty FullName)
 [DetachProbe]::keybd_event(17,0,0,[UIntPtr]::Zero)
 [DetachProbe]::keybd_event(83,0,0,[UIntPtr]::Zero)
 [DetachProbe]::keybd_event(83,0,2,[UIntPtr]::Zero)
 [DetachProbe]::keybd_event(17,0,2,[UIntPtr]::Zero)
 Wait-Video {
  $newPng=@(Get-ChildItem -LiteralPath $saved -Filter '*.png' -ErrorAction SilentlyContinue|Where-Object FullName -NotIn $beforePng)
  if($newPng.Count -ne 1){return $false}
  try{$readable=[IO.File]::Open($newPng[0].FullName,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::None);$readable.Dispose();return $true}catch{return $false}
 } ($Name+' PNG saved')
 if($editor.HasExited -or [VideoReadProbe]::State($canvas) -ne $ExpectedState){throw "$Name changed or closed the current capture"}
 $focusAfter=[VideoReadProbe]::GetForegroundWindow();[uint32]$ownerAfter=0
 [void][DetachProbe]::GetWindowThreadProcessId($focusAfter,[ref]$ownerAfter)
 [pscustomobject]@{before=$focusBefore.ToInt64();after=$focusAfter.ToInt64();before_process=$ownerBefore;after_process=$ownerAfter}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt ($Name+'-focus.json')) -Encoding UTF8
 if($ownerAfter -ne $editor.Id){throw "$Name lost editor keyboard focus after exporting the frame"}
 $png=@(Get-ChildItem -LiteralPath $saved -Filter '*.png'|Where-Object FullName -NotIn $beforePng)[0].FullName
 $bitmap=[Drawing.Bitmap]::new($png)
 try{
  if($bitmap.Width -ne $Width -or $bitmap.Height -ne $Height){throw "$Name saved the wrong visible region"}
  if($Width -eq 500){$pixel=$bitmap.GetPixel(0,0)}else{$pixel=$bitmap.GetPixel(300,200)}
  if($pixel.R -ne 25 -or $pixel.G -ne 175 -or $pixel.B -ne 95){throw "$Name used a stale frame or captured the editor border: $pixel"}
  if($ExpectedState -eq 3){$stroke=if($Width -eq 500){$bitmap.GetPixel(300,120)}else{$bitmap.GetPixel(600,320)};if($stroke.R -lt 160 -or $stroke.G -gt 130){throw "$Name lost the current editor annotations"}}
 }finally{$bitmap.Dispose()}
 [DetachProbe]::OtherFrame()
 Wait-Video {[DetachProbe]::Pixel(350,220).R -eq 200} ($Name+' keeps the desktop live')
 [DetachProbe]::FinalFrame()
}
function Video-Click([int]$X,[int]$Y){[DetachProbe]::Approach($X,$Y);if([DetachProbe]::WindowAt($X,$Y) -ne $canvas){throw "Recording canvas does not receive clicks at $X,$Y; actual=$([DetachProbe]::WindowAt($X,$Y)), canvas=$canvas, fixture=$([DetachProbe]::FixtureWindow)"};[DetachProbe]::Click($X,$Y)}
function Video-Drag([int]$X,[int]$Y,[int]$EndX,[int]$EndY){[DetachProbe]::Approach($X,$Y);if([DetachProbe]::WindowAt($X,$Y) -ne $canvas){throw "Recording canvas does not receive drags at $X,$Y; actual=$([DetachProbe]::WindowAt($X,$Y)), canvas=$canvas, fixture=$([DetachProbe]::FixtureWindow)"};[DetachProbe]::Drag($X,$Y,$EndX,$EndY)}
function Check-AnnotationFrame([string]$File,[double]$Time,[string]$Name,[bool]$Pen,[bool]$Circle){
 $frame=Join-Path $attempt ($Name+'.png')
 $at=$Time.ToString('0.000',[Globalization.CultureInfo]::InvariantCulture)
 [void](Run-VideoUtility $ffmpeg @('-v','error','-ss',$at,'-i',('"'+$File+'"'),'-frames:v','1',('"'+$frame+'"')) ($Name+'-decode'))
 $bitmap=New-Object Drawing.Bitmap($frame)
 try {
  $redPen=0;$redCircle=0;$oldCircle=0
  foreach($x in 260..360){foreach($y in 116..124){$pixel=$bitmap.GetPixel($x,$y);if($pixel.R -gt 160 -and $pixel.G -lt 130 -and $pixel.B -lt 150){$redPen++}}}
  foreach($x in 383..417){foreach($y in 173..207){$pixel=$bitmap.GetPixel($x,$y);if($pixel.R -gt 160 -and $pixel.G -lt 130 -and $pixel.B -lt 150){$redCircle++}}}
  foreach($x in 283..317){foreach($y in 143..177){$pixel=$bitmap.GetPixel($x,$y);if($pixel.R -gt 160 -and $pixel.G -lt 130 -and $pixel.B -lt 150){$oldCircle++}}}
  if(($Pen -and $redPen -lt 80) -or (-not $Pen -and $redPen -gt 10)){throw "$Name pen differs: $redPen red pixels"}
  if(($Circle -and $redCircle -lt 200) -or (-not $Circle -and $redCircle -gt 10)){throw "$Name circle differs: $redCircle red pixels"}
  if($oldCircle -gt 10){throw "$Name left pixels at the old step position: $oldCircle"}
  [pscustomobject]@{time=$Time;pen_pixels=$redPen;circle_pixels=$redCircle;old_circle_pixels=$oldCircle}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt ($Name+'.json')) -Encoding UTF8
 }finally{$bitmap.Dispose()}
}
try {
 if($Scenario -eq 'escape'){
  Invoke-InteractiveScenario $session 'Видео: Esc до записи, во время записи и на паузе' 'На учебном окне проверяются закрытие камеры по Esc, сброс инструментов и передача Esc приложению во время записи. Проверка повторяется с Detach.' {
   $script:attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
   $previousConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
   $script:microphoneId=$null;$script:editor=$null
   function Reset-VideoToolWithEscape {
    if(-not [DetachProbe]::ActivateFixture()){throw [FastShot.Testing.TestEnvironmentException]::new('The fixture could not take focus for the Escape check',$null)}
    [DetachProbe]::PaletteClick($palette,61,15);[DetachProbe]::Approach(850,350)
    Wait-Video {try{return [DetachProbe]::BrushSize() -gt 0}catch{return $false}} 'Pen before Escape'
    [DetachProbe]::Escape()
    Wait-Video {try{$null=[DetachProbe]::BrushSize();return $false}catch{return ([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -eq 0}} 'first Escape resets Pen to Move'
    [DetachProbe]::Escape()
    Wait-Video {([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -ne 0} 'second Escape switches Move to Pointer'
   }
   function Close-VideoWithEscape {
    $before=[DetachProbe]::Escapes;[DetachProbe]::Escape()
    Wait-Video {$editor.HasExited} 'idle camera closes on third Escape'
    if($editor.ExitCode -ne 0 -or [DetachProbe]::Escapes -ne $before){throw 'Closing the idle camera failed or leaked Escape to the fixture'}
    [DetachProbe]::Escape()
    Wait-Video {[DetachProbe]::Escapes -eq $before+1} 'closed camera releases Escape to the fixture'
   }
   try{
    [DetachProbe]::StartFixture();[DetachProbe]::ResizeFixture(1040,900);[DetachProbe]::FinalFrame()
    foreach($detach in @($false,$true)){
     $script:saved=[IO.Path]::GetFullPath((Join-Path $attempt ('escape-'+$detach)))
     foreach($record in @($false,$true)){
      Write-Output ("Escape case: Detach=$detach, recording=$record")
      Start-VideoEditor 'mp4' $false $false
      # The camera is already enabled; Detach preserves its mode.
      if($detach){[DetachProbe]::PaletteClick($palette,15,40);Delay-Video 200}
      if($record){
       [DetachProbe]::PaletteClick($palette,70,98)
       Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'silent recording starts'
      }
      Reset-VideoToolWithEscape
      if($record){
       $before=[DetachProbe]::Escapes;[DetachProbe]::Escape()
       Wait-Video {[DetachProbe]::Escapes -eq $before+1 -and [VideoReadProbe]::State($canvas) -eq 3} 'Escape reaches fixture while recording continues'
       [DetachProbe]::PaletteClick($palette,182,98)
       Wait-Video {[VideoReadProbe]::State($canvas) -eq 4} 'recording pauses'
       if(-not [DetachProbe]::ActivateFixture()){throw [FastShot.Testing.TestEnvironmentException]::new('The fixture could not take focus while paused',$null)}
       $before=[DetachProbe]::Escapes;[DetachProbe]::Escape()
       Wait-Video {[DetachProbe]::Escapes -eq $before+1 -and [VideoReadProbe]::State($canvas) -eq 4} 'Escape reaches fixture without stopping paused recording'
       [DetachProbe]::PaletteClick($palette,247,98)
       Wait-Video {[VideoReadProbe]::State($canvas) -eq 0} 'explicit Stop finalizes recording'
       if(-not [DetachProbe]::ActivateFixture()){throw [FastShot.Testing.TestEnvironmentException]::new('The fixture could not take focus after Stop',$null)}
      }
      Close-VideoWithEscape
     }
    }
    @{idle_escape='passed';recording_escape='passed';paused_escape='passed';escape_after_stop='passed';detach='passed'}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
    Write-Output ('Video Escape checks: OK; '+$attempt)
   }finally{
    [DetachProbe]::StopFixture();$session.CleanupAttemptProcesses();$env:FASTSHOT_CONFIG_DIR=$previousConfig
   }
  }
  return
 }
 if($Scenario -eq 'mouse'){
  Invoke-InteractiveScenario $session 'Видео: ореол и удержание кнопок мыши' 'В учебном окне проверяются цвета трёх кнопок, перетаскивание и продолжение анимации после отпускания в MP4 и GIF, а также отключение эффекта.' {
   $script:attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
   $previousConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
   $script:microphoneId=$null;$script:editor=$null
   try{
    [DetachProbe]::StartFixture();[DetachProbe]::ResizeFixture(1040,900);[DetachProbe]::FinalFrame()
    foreach($case in @(@('mp4',$true),@('gif',$true),@('gif',$false))){
     $format=[string]$case[0];$enabled=[bool]$case[1];$name=$format+'-'+$enabled.ToString().ToLowerInvariant()
     $script:saved=[IO.Path]::GetFullPath((Join-Path $attempt $name))
     Start-VideoEditor $format $false $false $enabled
     [DetachProbe]::PaletteClick($palette,70,98)
     Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} ($name+' recording starts')
     $clicks=[DetachProbe]::Clicks;[DetachProbe]::Click(120,90)
     Wait-Video {[DetachProbe]::Clicks -eq $clicks+1} 'mouse hook preserves clicks in the underlying app'
     [DetachProbe]::Approach(550,340)
     [DetachProbe]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
     try{
      Delay-Video 350
      [DetachProbe]::Move(600,340);Delay-Video 350
     }finally{[DetachProbe]::mouse_event(4,0,0,0,[UIntPtr]::Zero)}
     Delay-Video 650
     foreach($button in @(@(650,8,16),@(750,32,64))){
      [DetachProbe]::Approach($button[0],340)
      [DetachProbe]::mouse_event([uint32]$button[1],0,0,0,[UIntPtr]::Zero)
      try{Delay-Video 350}finally{[DetachProbe]::mouse_event([uint32]$button[2],0,0,0,[UIntPtr]::Zero)}
      Delay-Video 650
     }
     [DetachProbe]::PaletteClick($palette,247,98)
     Wait-Video {[VideoReadProbe]::State($canvas) -eq 0 -and @(Get-ChildItem -LiteralPath $saved -Filter ('*.'+$format)|Where-Object Name -NotMatch '\.recording\.').Count -eq 1} ($name+' recording saved')
     $recording=@(Get-ChildItem -LiteralPath $saved -Filter ('*.'+$format)|Where-Object Name -NotMatch '\.recording\.')[0].FullName
     Close-VideoEditor
     [void](Run-VideoUtility $ffmpeg @('-v','error','-i',('"'+$recording+'"'),'-an','-fps_mode','passthrough','-pix_fmt','rgb24','-f','rawvideo',('"'+(Join-Path $attempt ($name+'.rgb'))+'"')) ($name+'-decode'))
    }
    [void](Run-VideoUtility $python @(('"'+(Join-Path $PSScriptRoot 'analyze-mouse-effects.py')+'"'),('"'+$attempt+'"')) 'mouse-effects-analysis')
    Write-Output ('Mouse effects checks: OK; '+$attempt)
   }finally{
    [DetachProbe]::StopFixture();$session.CleanupAttemptProcesses();$env:FASTSHOT_CONFIG_DIR=$previousConfig
   }
  }
  return
 }
 if($Scenario -eq 'controls'){
  Invoke-InteractiveScenario $session 'Запись: рамка, звук и уведомления' 'Короткая проверка перемещения области, переключения обоих источников звука, панели и уведомлений. Используется учебное окно и тихий тестовый сигнал.' {
   $script:attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
   $previousConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
   $script:saved=[IO.Path]::GetFullPath((Join-Path $attempt 'FastShot live controls'));$script:microphoneId=$null;$script:editor=$null;$script:tray=$null;$script:openedExplorerHandle=[IntPtr]::Zero;$player=$null;$toneStream=$null
   try{
    if([VideoReadProbe]::ForegroundClass() -eq 'ControlCenterWindow'){[DetachProbe]::Escape();Wait-Video {[VideoReadProbe]::ForegroundClass() -ne 'ControlCenterWindow'} 'dismiss Windows quick settings'}
    [DetachProbe]::StartFixture();[DetachProbe]::ResizeFixture(1040,900);[DetachProbe]::FinalFrame()
    [void](Run-VideoUtility $binary @('--notification-preview',('"'+(Join-Path $attempt 'notification-previews')+'"')) 'notification-previews')
    $microphones=Run-VideoUtility $binary @('--recording-device-list') 'live-microphones'
    $devices=@([IO.File]::ReadAllText($microphones)|ConvertFrom-Json|ForEach-Object { $_ })
    $cable=@($devices|Where-Object {$_.name -like '*CABLE Output*'})
    if(-not $cable.Count){throw [FastShot.Testing.TestEnvironmentException]::new('The live audio check needs the existing CABLE test microphone endpoint',$null)}
    $script:microphoneId=$cable[0].id
    Start-VideoEditor 'mp4' $false $false
    $script:tray=Start-InteractiveProcess -Session $session -FilePath $binary -RedirectStandardError (Join-Path $attempt 'tray-notices.err') -PassThru
    Wait-Video {[VideoReadProbe]::FindClass($tray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero} 'test-owned notification tray'
    [DetachProbe]::PaletteClick($palette,38,15)
    Save-CurrentFrame 'notice-save' 500 250 0
    $png=@(Get-ChildItem -LiteralPath $saved -Filter '*.png'|Sort-Object LastWriteTimeUtc)[-1].FullName
    Wait-Video {$script:notice=[VideoReadProbe]::FindClass($tray.Id,'FastShotCopyNotification');$notice -ne [IntPtr]::Zero -and [VideoReadProbe]::NoticeMessage($notice) -like '*Скриншот сохранён*'} 'screenshot saved notification'
    Check-SavedFileLink $png -Notification -Name 'screenshot-notice'
    [DetachProbe]::PaletteClick($palette,38,15)
    $beforePng=@(Get-ChildItem -LiteralPath $saved -Filter '*.png'|Select-Object -ExpandProperty FullName)
    [DetachProbe]::keybd_event(17,0,0,[UIntPtr]::Zero);[DetachProbe]::keybd_event(67,0,0,[UIntPtr]::Zero);[DetachProbe]::keybd_event(67,0,2,[UIntPtr]::Zero);[DetachProbe]::keybd_event(17,0,2,[UIntPtr]::Zero)
    Wait-Video {@(Get-ChildItem -LiteralPath $saved -Filter '*.png'|Where-Object FullName -NotIn $beforePng).Count -eq 1} 'copy also saves a PNG'
    $png=@(Get-ChildItem -LiteralPath $saved -Filter '*.png'|Where-Object FullName -NotIn $beforePng)[0].FullName
    Wait-Video {[VideoReadProbe]::NoticeMessage($notice) -like '*скопирован*и сохранён*'} 'copy notification mentions the clipboard and saved file'
    Check-SavedFileLink $png -Notification -Name 'copy-and-save-notice'
    [DetachProbe]::DragWindow($palette,280,15,300,170);Delay-Video 200
    $bar=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($palette,[ref]$bar)
    if([Math]::Abs($bar.Left-300) -gt 2 -or [Math]::Abs($bar.Top-170) -gt 2){throw 'Empty toolbar space did not start the calibrated native drag'}
    $sizeBar=[VideoReadProbe]::SizeBar($editor.Id);$label=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($sizeBar,[ref]$label)
    if($label.Left -lt $bar.Right -and $label.Right -gt $bar.Left -and $label.Top -lt $bar.Bottom -and $label.Bottom -gt $bar.Top){throw 'The canvas size label overlaps the toolbar'}
    if($label.Left -lt 300 -or $label.Top -lt 200 -or $label.Right -gt 800 -or $label.Bottom -gt 450){throw 'A size-label collision did not move it straight inside the selected area'}
    [DetachProbe]::Screenshot((Join-Path $attempt 'label-avoids-toolbar.png'))
    [DetachProbe]::DragWindow($palette,265,40,700,550);Delay-Video 200
    $bar=New-Object DetachProbe+RECT;[void][DetachProbe]::GetWindowRect($palette,[ref]$bar)
    if([Math]::Abs($bar.Left-700) -gt 2 -or [Math]::Abs($bar.Top-550) -gt 2){throw 'Empty action-row space did not drag the toolbar'}
    # A quiet playback signal tests loopback; the separate cable supplies 880 Hz to the selected microphone.
    if(-not [VideoReadProbe]::StartCableTone()){throw 'The virtual microphone tone could not be started'}
    $toneStream=New-Object IO.MemoryStream;$writer=New-Object IO.BinaryWriter($toneStream)
    $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF'));$writer.Write([int](36+48000*2));$writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '));$writer.Write([int]16);$writer.Write([int16]1);$writer.Write([int16]1);$writer.Write([int]48000);$writer.Write([int]96000);$writer.Write([int16]2);$writer.Write([int16]16);$writer.Write([Text.Encoding]::ASCII.GetBytes('data'));$writer.Write([int]96000)
    for($sample=0;$sample -lt 48000;$sample++){$writer.Write([int16]([Math]::Sin(2*[Math]::PI*440*$sample/48000)*1200))};$writer.Flush();$toneStream.Position=0
    $player=New-Object Media.SoundPlayer($toneStream);$player.Load();$player.PlayLooping()
    [DetachProbe]::PaletteClick($palette,70,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'recording starts with both sources off'
    $script:recordClock=[Diagnostics.Stopwatch]::StartNew();$markers=@{}
    Delay-Video 900;$markers.silent_start=Video-Marker
    [DetachProbe]::PaletteClick($palette,61,15);Video-Drag 560 320 680 320
    Delay-Video 650;$beforeMove=Video-Marker
    [DetachProbe]::PaletteClick($palette,38,15);Video-Drag 500 350 600 430
    Delay-Video 650;$afterMove=Video-Marker
    [DetachProbe]::PaletteClick($palette,158,73)
    Delay-Video 1000;$markers.system_on=Video-Marker
    [DetachProbe]::PaletteClick($palette,158,73)
    Delay-Video 850;$markers.system_off=Video-Marker
    [DetachProbe]::PaletteClick($palette,182,73)
    Delay-Video 1000;$markers.microphone_on=Video-Marker
    [DetachProbe]::PaletteClick($palette,182,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 4} 'pause for moving the region and changing sound'
    $recordClock.Stop()
    [DetachProbe]::PaletteClick($palette,182,73)
    Video-Drag 500 350 450 320
    [DetachProbe]::PaletteClick($palette,182,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'resume after changing source while paused'
    $recordClock.Start()
    Delay-Video 900;$markers.microphone_off=Video-Marker
    [DetachProbe]::PaletteClick($palette,247,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 0 -and @(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object Name -NotMatch '\.recording\.').Count -eq 1} 'moved recording saved'
    $recording=@(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object Name -NotMatch '\.recording\.')[0].FullName
    Wait-Video {[VideoReadProbe]::NoticeMessage($notice) -like '*Видео сохранено*'} 'saved video notification'
    Check-SavedFileLink $recording -Notification -Name 'video-notice'
    $metadata=Run-VideoUtility $ffprobe @('-v','error','-show_streams','-of','json',('"'+$recording+'"')) 'live-recording-streams'
    $streams=([IO.File]::ReadAllText($metadata)|ConvertFrom-Json).streams
    $video=@($streams|Where-Object codec_type -EQ 'video')[0]
    if($video.width -ne 500 -or $video.height -ne 250 -or @($streams|Where-Object codec_type -EQ 'audio').Count -ne 1){throw 'Moving or enabling audio changed the output stream dimensions'}
    foreach($frame in @(@('before-pan',$beforeMove),@('after-pan',$afterMove))){$at=([double]$frame[1]).ToString('0.000',[Globalization.CultureInfo]::InvariantCulture);[void](Run-VideoUtility $ffmpeg @('-v','error','-ss',$at,'-i',('"'+$recording+'"'),'-frames:v','1',('"'+(Join-Path $attempt ($frame[0]+'.png'))+'"')) $frame[0])}
    $wav=Join-Path $attempt 'live-audio.wav'
    [void](Run-VideoUtility $ffmpeg @('-v','error','-i',('"'+$recording+'"'),'-vn','-ac','1','-ar','48000','-c:a','pcm_s16le',('"'+$wav+'"')) 'live-audio')
    $markers|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt 'audio-markers.json') -Encoding UTF8
    [void](Run-VideoUtility $python @(('"'+(Join-Path $PSScriptRoot 'analyze-recording-controls.py')+'"'),('"'+$attempt+'"')) 'live-media-analysis')
    $preferences=Get-Content -LiteralPath (Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json') -Raw|ConvertFrom-Json;$preferences.autosave=$false
    [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),($preferences|ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
    [void](Run-VideoUtility $binary @('--quick-capture') 'copy-only-notice')
    Wait-Video {[DetachProbe]::IsWindowVisible($notice) -and [VideoReadProbe]::NoticeMessage($notice) -like '*скопирован в буфер*'} 'copy-only notification'
    if([DetachProbe]::IsWindowVisible([VideoReadProbe]::Child($notice,4))){throw 'A copy-only notification shows a file action without a file'}
    [DetachProbe]::PaletteClick($notice,([VideoReadProbe]::FullscreenX($notice)-9),22)
    Wait-Video {-not [DetachProbe]::IsWindowVisible($notice)} 'notification close button'
    [pscustomobject]@{recording=$recording;moving_recording='passed';audio_toggles='passed';pause_controls='passed';native_whitespace_drag='passed';size_label_avoids_tools='passed';screenshot_notification='passed';copy_and_save_notification='passed';video_notification='passed'}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
    Write-Output ('Live controls checks: OK; '+$attempt)
   }finally{
    if($script:openedExplorerHandle -ne [IntPtr]::Zero -and [VideoReadProbe]::IsWindow($script:openedExplorerHandle)){[void][DetachProbe]::PostMessageW($script:openedExplorerHandle,0x10,[IntPtr]::Zero,[IntPtr]::Zero)}
    if($player){$player.Stop();$player.Dispose()};if($toneStream){$toneStream.Dispose()};[VideoReadProbe]::StopCableTone()
    [DetachProbe]::StopFixture();$session.CleanupAttemptProcesses();$env:FASTSHOT_CONFIG_DIR=$previousConfig
   }
  }
  return
 }
 if($Scenario -eq 'export'){
  Invoke-InteractiveScenario $session 'Свежие кадры и сохранённый файл' 'Короткая проверка рамки, Проводника и PNG без закрытия редактора. Используется учебное окно, запись без звука.' {
   $script:attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
   $previousConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
   $script:saved=[IO.Path]::GetFullPath((Join-Path $attempt 'FastShot export checks'));$script:microphoneId=$null;$script:editor=$null;$script:openedExplorerHandle=[IntPtr]::Zero
   try{
    if([VideoReadProbe]::ForegroundClass() -eq 'ControlCenterWindow'){[DetachProbe]::Escape();Wait-Video {[VideoReadProbe]::ForegroundClass() -ne 'ControlCenterWindow'} 'dismiss Windows quick settings'}
    [DetachProbe]::StartFixture();[DetachProbe]::ResizeFixture(1040,900)
    Start-VideoEditor 'mp4' $false $false
    [DetachProbe]::PaletteClick($palette,222,15);Delay-Video 250
    [DetachProbe]::ScreenshotWindow($palette,(Join-Path $attempt 'compact-picker.png'))
    [DetachProbe]::PaletteClick($palette,222,15);Delay-Video 200
    Video-Drag 550 325 570 345
    Video-Drag 320 220 300 200
    [DetachProbe]::PaletteClick($palette,70,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'short silent recording starts'
    Delay-Video 700
    [DetachProbe]::PaletteClick($palette,247,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 0 -and @(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object Name -NotMatch '\.recording\.').Count -eq 1} 'short recording saved'
    $recording=@(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object Name -NotMatch '\.recording\.')[0].FullName
    $metadata=Run-VideoUtility $ffprobe @('-v','error','-show_streams','-of','json',('"'+$recording+'"')) 'shared-frame-region'
    $stream=@(([IO.File]::ReadAllText($metadata)|ConvertFrom-Json).streams|Where-Object codec_type -EQ 'video')[0]
    if($stream.width -ne 520 -or $stream.height -ne 270){throw 'Camera move and resize did not update the selected recording region'}
    Check-SavedFileLink $recording
    Close-VideoEditor
    foreach($detach in @($false,$true)){
     if($detach){[DetachProbe]::CoverDesktop()}
     Start-VideoEditor 'mp4' $false $false
     if($detach){[DetachProbe]::PaletteClick($palette,15,40);Delay-Video 200;[DetachProbe]::PaletteClick($palette,63,40);Delay-Video 200}
     [DetachProbe]::PaletteClick($palette,38,15)
     [DetachProbe]::FinalFrame();Delay-Video 150
     $width=if($detach){[Windows.Forms.SystemInformation]::VirtualScreen.Width}else{500}
     $height=if($detach){[Windows.Forms.SystemInformation]::VirtualScreen.Height}else{250}
     Save-CurrentFrame ('export-'+$detach+'-first') $width $height 0
     Save-CurrentFrame ('export-'+$detach+'-repeat') $width $height 0
     if($detach){[DetachProbe]::PaletteClick($palette,63,40);Delay-Video 200}
     if(-not [DetachProbe]::ActivateFixture()){throw [FastShot.Testing.TestEnvironmentException]::new('The underlying fixture could not be restored before recording',$null)}
     [DetachProbe]::PaletteClick($palette,70,98)
     Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'recording remains available after saving snapshots'
     [DetachProbe]::PaletteClick($palette,61,15)
     Video-Drag 530 320 730 320
     [DetachProbe]::PaletteClick($palette,38,15)
     Save-CurrentFrame ('export-'+$detach+'-recording') $width $height 3
     [DetachProbe]::PaletteClick($palette,247,98)
     Wait-Video {[VideoReadProbe]::State($canvas) -eq 0} 'recording explicitly stopped after PNG export'
     Close-VideoEditor
    }
    @{shared_frame='passed';compact_picker='passed';new_explorer_selected_file='passed';camera_png_without_close='passed';detach_png_without_close='passed';png_during_recording='passed';repeated_shortcuts_and_focus='passed'}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
    Write-Output "Focused export checks: OK; $attempt"
   }finally{
    if($script:openedExplorerHandle -ne [IntPtr]::Zero -and [VideoReadProbe]::IsWindow($script:openedExplorerHandle)){[void][DetachProbe]::PostMessageW($script:openedExplorerHandle,0x10,[IntPtr]::Zero,[IntPtr]::Zero)}
    [DetachProbe]::StopFixture();$session.CleanupAttemptProcesses();$env:FASTSHOT_CONFIG_DIR=$previousConfig
   }
  }
  return
 }
 Invoke-InteractiveScenario $session 'Запись MP4 со звуком, паузой и GIF' 'На учебном окне проверяются видео области, пауза, сохранение и GIF. Будет воспроизводиться тихий тестовый тон; микрофон используется только если он доступен.' {
  $script:attempt=Join-Path $output ([Guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($attempt)
  $previousConfig=$env:FASTSHOT_CONFIG_DIR;$env:FASTSHOT_CONFIG_DIR=Join-Path $attempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
  $script:saved=[IO.Path]::GetFullPath((Join-Path $attempt 'FastShot recordings'));$script:editor=$null;$player=$null;$toneStream=$null;$script:openedExplorer=$null;$script:openedExplorerHandle=[IntPtr]::Zero
  try {
   if([VideoReadProbe]::ForegroundClass() -eq 'ControlCenterWindow'){
    [DetachProbe]::Escape()
    Wait-Video {[VideoReadProbe]::ForegroundClass() -ne 'ControlCenterWindow'} 'transient Windows quick settings dismiss before fixture setup'
   }
   $deviceFile=Run-VideoUtility $binary @('--recording-device-list') 'microphones'
   $devices=[IO.File]::ReadAllText($deviceFile)|ConvertFrom-Json
   $cable=@($devices|Where-Object {$_.name -like 'CABLE Output*'})
   $script:microphoneId=if($cable.Count){$cable[0].id}elseif($devices.Count){$devices[0].id}else{$null}
   if($null -ne $microphoneId -and $microphoneId -isnot [string]){throw 'The test microphone endpoint must be a single string'}
   [DetachProbe]::StartFixture()
   Wait-Video {[DetachProbe]::FixtureWindow -ne [IntPtr]::Zero} 'FastShot synthetic fixture'
   # Keep the underlying test app beneath the taller recording controls too.
   [DetachProbe]::ResizeFixture(1040,900)
   $session.RequireActive();$virtualTone=$cable.Count -gt 0 -and [VideoReadProbe]::StartCableTone()
   # A quiet, test-owned playback stream exercises real WASAPI loopback.
   $toneStream=New-Object IO.MemoryStream;$writer=New-Object IO.BinaryWriter($toneStream)
   $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF'));$writer.Write([int](36+48000*2));$writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '));$writer.Write([int]16);$writer.Write([int16]1);$writer.Write([int16]1);$writer.Write([int]48000);$writer.Write([int]96000);$writer.Write([int16]2);$writer.Write([int16]16);$writer.Write([Text.Encoding]::ASCII.GetBytes('data'));$writer.Write([int]96000)
   for($sample=0;$sample -lt 48000;$sample++){$writer.Write([int16]([Math]::Sin(2*[Math]::PI*440*$sample/48000)*1200))};$writer.Flush();$toneStream.Position=0
   $player=New-Object Media.SoundPlayer($toneStream);$player.Load();$player.PlayLooping()
   Start-VideoEditor 'mp4' ($devices.Count -gt 0)
   $initialColor=[DetachProbe]::Pixel(350,220).ToArgb()
   Wait-Video {[DetachProbe]::Pixel(350,220).ToArgb() -ne $initialColor} 'live desktop before the countdown'
   [DetachProbe]::Screenshot((Join-Path $attempt 'camera-before-recording.png'))
   [DetachProbe]::PaletteClick($palette,222,15)
   Delay-Video 350
   [DetachProbe]::ScreenshotWindow($palette,(Join-Path $attempt 'compact-picker.png'))
   [DetachProbe]::PaletteClick($palette,222,15)
   Delay-Video 250
   foreach($hintButton in @(@(61,15),@(111,40))){
    [DetachProbe]::Approach(850,350)
    Delay-Video 250
    $hintX=[VideoReadProbe]::HintX($palette);$hintY=[VideoReadProbe]::HintY($palette)
    $withoutHint=[DetachProbe]::Pixel($hintX,$hintY).ToArgb()
    $hintPoint=[DetachProbe]::PalettePoint($palette,$hintButton[0],$hintButton[1])
    [DetachProbe]::Approach($hintPoint.X,$hintPoint.Y)
    Wait-Video {[DetachProbe]::Pixel($hintX,$hintY).ToArgb() -ne $withoutHint} 'shared hint drawn below the native palette, for either button row'
   }
   [DetachProbe]::PaletteClick($palette,38,15)
   [DetachProbe]::FinalFrame()
   Save-CurrentFrame 'camera-idle' 500 250 0
   [DetachProbe]::PaletteClick($palette,70,98)
   Wait-Video {[VideoReadProbe]::Affinity($canvas) -eq 0x11 -and [VideoReadProbe]::Affinity($palette) -eq 0x11} 'canvas and controller excluded from capture'
   Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'MP4 encoder and audio clients started' 30
   $recordClock=[Diagnostics.Stopwatch]::StartNew()
   [DetachProbe]::PaletteClick($palette,61,15)
   Wait-Video {([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -eq 0} 'drawing receives input during recording'
   Video-Drag 530 320 730 320
   [DetachProbe]::PaletteClick($palette,199,15)
   Video-Click 600 360
   [DetachProbe]::PaletteClick($palette,38,15)
   Video-Drag 600 360 700 390
   Delay-Video 600;$drawAt=Video-Marker
   [DetachProbe]::keybd_event(46,0,0,[UIntPtr]::Zero);[DetachProbe]::keybd_event(46,0,2,[UIntPtr]::Zero)
   Delay-Video 500;$deletedAt=Video-Marker
   [DetachProbe]::PaletteClick($palette,159,40)
   Delay-Video 350
   [DetachProbe]::PaletteClick($palette,207,40)
   Delay-Video 500;$clearedAt=Video-Marker
   [DetachProbe]::PaletteClick($palette,159,40)
   Delay-Video 500;$restoredAt=Video-Marker
   Save-CurrentFrame 'camera-recording' 500 250 3
   if(-not [DetachProbe]::ActivateFixture()){throw [FastShot.Testing.TestEnvironmentException]::new('The underlying fixture could not be restored before testing pointer handoff',$null)}
   [DetachProbe]::PaletteClick($palette,61,15)
   [DetachProbe]::Approach(850,350)
   Wait-Video {try{return [DetachProbe]::BrushSize() -gt 0}catch{return $false}} 'Pen cursor before resetting the tool'
   [DetachProbe]::Escape()
   Wait-Video {try{$null=[DetachProbe]::BrushSize();return $false}catch{return ([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -eq 0}} 'Escape resets Pen to Move before the next press'
   [DetachProbe]::Escape()
   Wait-Video {([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -ne 0} 'pointer returns control to the application'
   $escapesBefore=[DetachProbe]::Escapes
   [DetachProbe]::Escape()
   Wait-Video {[DetachProbe]::Escapes -eq $escapesBefore+1 -and [VideoReadProbe]::State($canvas) -eq 3} 'Escape reaches the application without stopping the recording'
   $beforeClicks=[DetachProbe]::Clicks
   if([VideoReadProbe]::GetAncestor([DetachProbe]::WindowAt(120,90),2) -ne [DetachProbe]::FixtureWindow){throw [FastShot.Testing.TestEnvironmentException]::new("The underlying fixture lost its position beneath the recording palette: $([VideoReadProbe]::Bounds($palette))",$null)}
   [DetachProbe]::Click(120,90)
   Wait-Video {[DetachProbe]::Clicks -eq $beforeClicks+1} 'pointer clicks through while video keeps recording'
   [DetachProbe]::PaletteClick($palette,182,98)
   Wait-Video {[VideoReadProbe]::State($canvas) -eq 4} 'video and audio paused'
   $pauseClock=[Diagnostics.Stopwatch]::StartNew()
   Delay-Video 2100
   [DetachProbe]::PaletteClick($palette,182,98)
   Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'video and audio resumed'
   $pauseClock.Stop()
   Delay-Video 1300
   [DetachProbe]::PaletteClick($palette,247,98)
   $recordClock.Stop();$expectedDuration=$recordClock.Elapsed.TotalSeconds-$pauseClock.Elapsed.TotalSeconds
   Wait-Video {@(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object {$_.Name -notmatch '\.recording\.'}).Count -eq 1 -and [VideoReadProbe]::Affinity($canvas) -eq 0} 'MP4 finalized and overlay restored' 30
   $mp4=@(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object {$_.Name -notmatch '\.recording\.'})[0].FullName
   $metadataFile=Run-VideoUtility $ffprobe @('-v','error','-show_streams','-show_format','-of','json',('"'+$mp4+'"')) 'mp4-metadata'
   $metadata=[IO.File]::ReadAllText($metadataFile)|ConvertFrom-Json
   $video=@($metadata.streams|Where-Object codec_type -eq 'video');$audio=@($metadata.streams|Where-Object codec_type -eq 'audio')
   if($video.Count -ne 1 -or $video[0].width -ne 500 -or $video[0].height -ne 250 -or $video[0].codec_name -ne 'h264'){throw 'MP4 video stream differs from the selected physical region'}
   if($audio.Count -ne 1 -or $audio[0].codec_name -ne 'aac' -or $audio[0].sample_rate -ne '48000'){throw 'System/microphone mix is missing from MP4'}
   $duration=[double]::Parse($metadata.format.duration,[Globalization.CultureInfo]::InvariantCulture)
   if([Math]::Abs($duration-$expectedDuration) -gt 0.8){throw "Paused interval leaked into video duration: $duration, expected $expectedDuration"}
   Check-AnnotationFrame $mp4 $drawAt 'mp4-drawing-and-moved-step' $true $true
   Check-AnnotationFrame $mp4 $deletedAt 'mp4-step-deleted' $true $false
   Check-AnnotationFrame $mp4 $clearedAt 'mp4-clear' $false $false
   Check-AnnotationFrame $mp4 $restoredAt 'mp4-undo-clear' $true $true
   [void](Run-VideoUtility $ffmpeg @('-v','error','-i',('"'+$mp4+'"'),'-f','null','-') 'mp4-decode')
   $wav=Join-Path $attempt 'captured-audio.wav'
   [void](Run-VideoUtility $ffmpeg @('-v','error','-i',('"'+$mp4+'"'),'-vn','-ac','1','-ar','48000','-c:a','pcm_s16le',('"'+$wav+'"')) 'audio-decode')
   $audioCheck=Join-Path $attempt 'check-audio.py'
   [IO.File]::WriteAllText($audioCheck,@'
import array, json, math, statistics, sys, wave
with wave.open(sys.argv[1], 'rb') as source:
    rate = source.getframerate()
    values = array.array('h', source.readframes(source.getnframes()))
def amplitude(frequency):
    omega = math.tau * frequency / rate
    # Pausing joins independently phased sections. Measure short windows so
    # their phases cannot cancel a tone that is present in both sections.
    size = rate // 5
    windows = [values[start:start + size] for start in range(0, len(values) - size, size)]
    return statistics.median(2 * math.hypot(sum(value * math.sin(omega * i) for i, value in enumerate(chunk)), sum(value * math.cos(omega * i) for i, value in enumerate(chunk))) / len(chunk) for chunk in windows)
system, microphone = amplitude(440), amplitude(880)
print(json.dumps({'system_440hz': system, 'selected_microphone_880hz': microphone}))
assert system > 50, 'System playback tone is absent from the recording'
if sys.argv[2] == 'True':
    assert microphone > 50, 'Selected virtual microphone tone is absent from the recording'
'@,[Text.UTF8Encoding]::new($false))
   [void](Run-VideoUtility $python @(('"'+$audioCheck+'"'),('"'+$wav+'"'),[string]$virtualTone) 'mixed-audio-check')
   Check-SavedFileLink $mp4
   Close-VideoEditor
   Start-VideoEditor 'gif' $false
   [DetachProbe]::PaletteClick($palette,70,98)
   Wait-Video {[VideoReadProbe]::Affinity($canvas) -eq 0x11} 'GIF capture started'
   Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} 'GIF encoder started'
   $recordClock=[Diagnostics.Stopwatch]::StartNew()
   [DetachProbe]::PaletteClick($palette,61,15)
   Video-Drag 530 320 730 320
   Delay-Video 650;$gifDrawAt=Video-Marker
   [DetachProbe]::PaletteClick($palette,207,40)
   Delay-Video 500;$gifClearAt=Video-Marker
   [DetachProbe]::PaletteClick($palette,247,98)
   Wait-Video {@(Get-ChildItem -LiteralPath $saved -Filter '*.gif'|Where-Object {$_.Name -notmatch '\.recording\.'}).Count -eq 1} 'GIF finalized' 30
   $gif=@(Get-ChildItem -LiteralPath $saved -Filter '*.gif'|Where-Object {$_.Name -notmatch '\.recording\.'})[0].FullName
   $gifMetadata=Run-VideoUtility $ffprobe @('-v','error','-show_streams','-show_format','-of','json',('"'+$gif+'"')) 'gif-metadata'
   $gifInfo=[IO.File]::ReadAllText($gifMetadata)|ConvertFrom-Json
   if(@($gifInfo.streams).Count -ne 1 -or $gifInfo.streams[0].codec_name -ne 'gif' -or $gifInfo.streams[0].width -ne 500 -or $gifInfo.streams[0].height -ne 250){throw 'GIF output has unexpected dimensions or audio'}
   Check-AnnotationFrame $gif $gifDrawAt 'gif-drawing' $true $false
   Check-AnnotationFrame $gif $gifClearAt 'gif-clear' $false $false
   [void](Run-VideoUtility $ffmpeg @('-v','error','-i',('"'+$gif+'"'),'-f','null','-') 'gif-decode')
   Close-VideoEditor
   [DetachProbe]::CoverDesktop()
   foreach($wideMode in @('monitor','detach')){
    $previousVideos=@(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Select-Object -ExpandProperty FullName)
    Start-VideoEditor 'mp4' $false
    if($wideMode -eq 'monitor'){
     $captureBounds=[Windows.Forms.Screen]::FromPoint([Drawing.Point]::new(550,325)).Bounds
     [DetachProbe]::PaletteClick($palette,15,15)
     Wait-Video {$script:sizeBar=[VideoReadProbe]::SizeBar($editor.Id);$sizeBar -ne [IntPtr]::Zero} 'independent size control remains clickable with the pointer'
     [DetachProbe]::PaletteClick($sizeBar,[VideoReadProbe]::FullscreenX($sizeBar),13)
     Delay-Video 350
     $monitorEdge=[DetachProbe]::PixelComposite($captureBounds.Left+[int]($captureBounds.Width/3),$captureBounds.Top)
     [pscustomobject]@{r=$monitorEdge.R;g=$monitorEdge.G;b=$monitorEdge.B;monitor=$captureBounds;canvas=[VideoReadProbe]::Bounds($canvas);size_bar=[VideoReadProbe]::Bounds($sizeBar)}|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $attempt 'fullscreen-edge.json') -Encoding UTF8
     if($monitorEdge.R -lt 130 -or [Math]::Abs([int]$monitorEdge.R-[int]$monitorEdge.B) -gt 35){throw 'Fullscreen must keep the camera border visible inside the monitor edges'}
    }else{
     $captureBounds=[Windows.Forms.SystemInformation]::VirtualScreen
     [DetachProbe]::PaletteClick($palette,63,40)
     Delay-Video 250
     [DetachProbe]::PaletteClick($palette,15,40)
     Wait-Video {([DetachProbe]::GetWindowLongPtrW($canvas,-20).ToInt64() -band 0x20) -ne 0} 'Detach selected before the camera'
     [DetachProbe]::PaletteClick($palette,63,40)
     Delay-Video 350
     if([VideoReadProbe]::SizeBar($editor.Id) -ne [IntPtr]::Zero){throw 'Detach plus camera must not restore the crop frame or its size control'}
     [DetachProbe]::PaletteClick($palette,38,15)
     Save-CurrentFrame 'detach-idle' $captureBounds.Width $captureBounds.Height 0
    }
    [DetachProbe]::PaletteClick($palette,70,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 3} ($wideMode+' recording starts') 30
    if($wideMode -eq 'monitor' -and [VideoReadProbe]::Affinity([VideoReadProbe]::SizeBar($editor.Id)) -ne 0x11){throw 'The monitor size control leaked into capture'}
    [DetachProbe]::PaletteClick($palette,61,15)
    Video-Drag 530 320 730 320
    if($wideMode -eq 'detach'){Save-CurrentFrame 'detach-recording' $captureBounds.Width $captureBounds.Height 3}
    Delay-Video 800
    [DetachProbe]::PaletteClick($palette,247,98)
    Wait-Video {[VideoReadProbe]::State($canvas) -eq 0 -and @(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object {$_.FullName -notin $previousVideos -and $_.Name -notmatch '\.recording\.'}).Count -eq 1} ($wideMode+' recording saved')
    $wideVideo=@(Get-ChildItem -LiteralPath $saved -Filter '*.mp4'|Where-Object {$_.FullName -notin $previousVideos -and $_.Name -notmatch '\.recording\.'})[0].FullName
    $wideMetadata=Run-VideoUtility $ffprobe @('-v','error','-show_streams','-of','json',('"'+$wideVideo+'"')) ($wideMode+'-metadata')
    $wideInfo=[IO.File]::ReadAllText($wideMetadata)|ConvertFrom-Json
    $wideStream=@($wideInfo.streams|Where-Object codec_type -eq 'video')[0]
    if($wideStream.width -ne ($captureBounds.Width+($captureBounds.Width%2)) -or $wideStream.height -ne ($captureBounds.Height+($captureBounds.Height%2))){throw "$wideMode capture dimensions differ from $captureBounds"}
    $wideFrame=Join-Path $attempt ($wideMode+'-frame.png')
    [void](Run-VideoUtility $ffmpeg @('-v','error','-ss','0.8','-i',('"'+$wideVideo+'"'),'-frames:v','1',('"'+$wideFrame+'"')) ($wideMode+'-decode'))
    $wideBitmap=[Drawing.Bitmap]::new($wideFrame)
    try{$penPixel=$wideBitmap.GetPixel(600-$captureBounds.Left,320-$captureBounds.Top);if($penPixel.R -lt 160 -or $penPixel.G -gt 130){throw "$wideMode recording did not composite its editor stroke"}}finally{$wideBitmap.Dispose()}
    Close-VideoEditor
   }
   $settingsProcess=Start-InteractiveProcess -Session $session -FilePath $binary -ArgumentList '--settings' -PassThru
   Wait-Video {$script:settingsWindow=[VideoReadProbe]::Settings($settingsProcess.Id);$settingsWindow -ne [IntPtr]::Zero} 'native recording preferences'
   $session.RequireActive();[VideoReadProbe]::ShowVideoSettings($settingsWindow)
   if([VideoReadProbe]::MicrophoneCount($settingsWindow) -lt 1+$devices.Count){throw 'Microphones are missing from the native settings selector'}
   if($virtualTone -and [VideoReadProbe]::SelectedMicrophone($settingsWindow) -notlike 'CABLE Output*'){throw ('Native settings did not retain the chosen microphone: '+[VideoReadProbe]::SelectedMicrophone($settingsWindow))}
   [void][DetachProbe]::PostMessageW($settingsWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
   Wait-Video {$settingsProcess.HasExited} 'settings close without changing preferences'
   if(@(Get-ChildItem -LiteralPath $saved -Filter '*.recording.*').Count){throw 'Temporary recording files remain after successful Stop'}
   [pscustomobject]@{mp4=$mp4;gif=$gif;duration=$duration;microphone=$microphoneId;virtual_microphone_tone=$virtualTone;microphone_settings='passed';mp4_pause_resume='passed';window_exclusion='passed';gif_result='passed';editor_during_recording='passed';annotation_frames='passed';pointer_click_through='passed';live_preview='passed';shared_native_hints='passed';escape_chain='passed';fullscreen_monitor='passed';detach_video='passed';size_control_exclusion='passed';persistent_current_frame_export='passed';saved_file_link='passed';compact_picker='passed'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath (Join-Path $attempt 'result.json') -Encoding UTF8
   Write-Output "Video capture, pause/resume, WASAPI, MP4/GIF decoding: OK; $attempt"
  } finally {
   if($script:openedExplorerHandle -ne [IntPtr]::Zero -and [VideoReadProbe]::IsWindow($script:openedExplorerHandle)){[void][DetachProbe]::PostMessageW($script:openedExplorerHandle,0x10,[IntPtr]::Zero,[IntPtr]::Zero)}
   if($player){$player.Stop();$player.Dispose()};if($toneStream){$toneStream.Dispose()};[VideoReadProbe]::StopCableTone()
   [DetachProbe]::StopFixture()
   $session.CleanupAttemptProcesses();$env:FASTSHOT_CONFIG_DIR=$previousConfig
  }
 }
} finally {$session.Dispose();Save-InteractiveTestReport $session}
