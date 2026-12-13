param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
if (@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.CommandLine -match '--capture|--demo|--detach' }).Count) {
    throw 'Leave the existing capture untouched before running synthetic verification'
}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition @'
using System;
using System.Drawing;
using System.Threading;
using System.Windows.Forms;
using System.Text;
using System.Runtime.InteropServices;
public static class DetachProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 private static void CheckInput(){if(InputGuard==null)throw new InvalidOperationException("Interactive input guard is not connected");InputGuard();}

 public delegate bool Callback(IntPtr window,IntPtr parameter);
 [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X,Y; }
 [StructLayout(LayoutKind.Sequential)] private struct MOUSEINPUT {public int X,Y;public uint Data,Flags,Time;public UIntPtr Extra;}
 [StructLayout(LayoutKind.Explicit)] private struct INPUTDATA {[FieldOffset(0)]public MOUSEINPUT Mouse;}
 [StructLayout(LayoutKind.Sequential)] private struct INPUT {public uint Type;public INPUTDATA Data;}
 [DllImport("user32.dll")] private static extern int GetSystemMetrics(int index);
 [DllImport("user32.dll",SetLastError=true)] private static extern uint SendInput(uint count,INPUT[] input,int size);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left,Top,Right,Bottom; }
 [StructLayout(LayoutKind.Sequential)] private struct GUIINFO {public int Size;public uint Flags;public IntPtr Active,Focus,Capture,MenuOwner,MoveSize,Caret;public RECT CaretRect;}
 [DllImport("user32.dll")] private static extern bool GetGUIThreadInfo(uint thread,ref GUIINFO info);
 [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(POINT point);
 public static IntPtr MouseCapture(IntPtr window){uint process;uint thread=GetWindowThreadProcessId(window,out process);var info=new GUIINFO{Size=Marshal.SizeOf(typeof(GUIINFO))};if(!GetGUIThreadInfo(thread,ref info))throw new Exception("Cannot inspect mouse capture");return info.Capture;}
 public static IntPtr WindowAt(int x,int y){return WindowFromPoint(new POINT{X=x,Y=y});}
 [StructLayout(LayoutKind.Sequential)] public struct CURSORINFO { public int Size,Flags; public IntPtr Cursor; public POINT Position; }
 [StructLayout(LayoutKind.Sequential)] public struct ICONINFO { public int IsIcon,HotX,HotY; public IntPtr Mask,Color; }
 [StructLayout(LayoutKind.Sequential)] public struct BITMAP { public int Type,Width,Height,WidthBytes; public ushort Planes,BitsPixel; public IntPtr Bits; }
 [DllImport("user32.dll")] public static extern bool GetCursorInfo(ref CURSORINFO cursor);
 [DllImport("user32.dll")] public static extern bool GetIconInfo(IntPtr cursor,out ICONINFO icon);
 [DllImport("gdi32.dll")] public static extern int GetObjectW(IntPtr bitmap,int size,out BITMAP data);
 [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr bitmap);
 [DllImport("kernel32.dll")] public static extern IntPtr OpenThread(uint access,bool inherit,uint thread);
 [DllImport("kernel32.dll")] public static extern uint SuspendThread(IntPtr thread);
 [DllImport("kernel32.dll")] public static extern uint ResumeThread(IntPtr thread);
 [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr handle);
 [DllImport("user32.dll")] public static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr window,StringBuilder text,int length);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr window,StringBuilder text,int length);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window,out RECT rect);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window,ref POINT point);
 [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr window,int index);
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
 [DllImport("user32.dll",EntryPoint="SetCursorPos")] private static extern bool NativeSetCursorPos(int x,int y); public static bool SetCursorPos(int x,int y){using(var permit=InputPermit(false)){CheckInput();return NativeSetCursorPos(x,y);}}
 [DllImport("user32.dll",EntryPoint="SetForegroundWindow")] private static extern bool NativeSetForegroundWindow(IntPtr window); public static bool SetForegroundWindow(IntPtr window){CheckInput();return NativeSetForegroundWindow(window);}
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window,IntPtr after,int x,int y,int width,int height,uint flags);
 [DllImport("user32.dll")] public static extern bool ReleaseCapture();
 [DllImport("user32.dll",EntryPoint="mouse_event")] private static extern void Nativemouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra); public static void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra){using(var permit=InputPermit((flags&~0x154u)==0 && flags!=0)){uint actual=flags;if((actual&~0x154u)!=0||actual==0)CheckInput();else actual=FilterMouseRelease(actual);if(actual!=0)Nativemouse_event(actual,x,y,data,new UIntPtr(0x46535431u));MouseStateChanged(flags);}}
 [DllImport("user32.dll",EntryPoint="keybd_event")] private static extern void Nativekeybd_event(byte key,byte scan,uint flags,UIntPtr extra); public static void keybd_event(byte key,byte scan,uint flags,UIntPtr extra){using(var permit=InputPermit((flags&2)!=0)){bool pressed=(flags&2)==0;if(pressed)CheckInput();if(pressed||AllowKeyRelease(key))Nativekeybd_event(key,scan,flags,new UIntPtr(0x46535431u));KeyStateChanged(key,pressed);}}
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 static Form fixture; static Panel block; static Thread fixtureThread; static int clicks; static int escapes; static bool final;
 public static IntPtr FixtureWindow; public static string Error;
 public static int Clicks {get{return Interlocked.CompareExchange(ref clicks,0,0);}}
 public static int Escapes {get{return Interlocked.CompareExchange(ref escapes,0,0);}}
 public static void StartFixture(){StopFixture();fixture=null;block=null;FixtureWindow=IntPtr.Zero;Error=null;clicks=0;escapes=0;final=false;var ready=new ManualResetEvent(false);fixtureThread=new Thread(()=>{
  try {SetThreadDpiAwarenessContext(new IntPtr(-4));fixture=new Form{Text="FastShot synthetic live fixture",FormBorderStyle=FormBorderStyle.None,StartPosition=FormStartPosition.Manual,Location=new Point(0,0),ClientSize=new Size(1040,620),AutoScaleMode=AutoScaleMode.None,BackColor=Color.FromArgb(240,245,251),KeyPreview=true};
   var title=new Panel{Location=new Point(0,0),Size=new Size(1040,32),BackColor=Color.FromArgb(55,65,80)};title.MouseDown+=(s,e)=>{if(e.Button==MouseButtons.Left){ReleaseCapture();SendMessageW(fixture.Handle,0xa1,new IntPtr(2),IntPtr.Zero);}};fixture.Controls.Add(title);
   var button=new Button{Text="Click through: 0",Location=new Point(40,70),Size=new Size(200,45)};button.Click+=(s,e)=>{button.Text="Click through: "+Interlocked.Increment(ref clicks);};fixture.Controls.Add(button);
   var label=new Label{Text="Escape count: 0",Location=new Point(40,140),Size=new Size(230,30)};fixture.Controls.Add(label);
   fixture.KeyDown+=(s,e)=>{if(e.KeyCode==Keys.Escape){label.Text="Escape count: "+Interlocked.Increment(ref escapes);e.Handled=true;}};
   block=new Panel{Location=new Point(300,160),Size=new Size(180,120),BackColor=Color.FromArgb(170,30,160)};fixture.Controls.Add(block);
   var timer=new System.Windows.Forms.Timer{Interval=180};bool alternate=false;timer.Tick+=(s,e)=>{if(!final){alternate=!alternate;block.BackColor=alternate?Color.FromArgb(20,110,210):Color.FromArgb(170,30,160);}};
   fixture.Shown+=(s,e)=>{FixtureWindow=fixture.Handle;SetWindowPos(fixture.Handle,IntPtr.Zero,0,0,1040,620,0x14);SetForegroundWindow(fixture.Handle);timer.Start();ready.Set();};Application.Run(fixture);timer.Dispose();
  }catch(Exception e){Error=e.ToString();ready.Set();}
 });fixtureThread.IsBackground=true;fixtureThread.SetApartmentState(ApartmentState.STA);fixtureThread.Start();if(!ready.WaitOne(5000))throw new Exception("Fixture did not start");if(Error!=null)throw new Exception(Error);}
 public static void CoverDesktop(){fixture.Invoke(new Action(()=>{fixture.Location=SystemInformation.VirtualScreen.Location;fixture.ClientSize=SystemInformation.VirtualScreen.Size;}));}
 public static void ResizeFixture(int width,int height){fixture.Invoke(new Action(()=>fixture.ClientSize=new Size(width,height)));}
 public static void FinalFrame(){fixture.Invoke(new Action(()=>{final=true;block.BackColor=Color.FromArgb(25,175,95);}));}
 public static void FixtureCursor(){CheckInput();fixture.Invoke(new Action(()=>fixture.Cursor=Cursors.Cross));}
 public static void OtherFrame(){fixture.Invoke(new Action(()=>{final=true;block.BackColor=Color.FromArgb(200,80,30);}));}
 public static void StopFixture(){if(fixture!=null&&!fixture.IsDisposed)fixture.BeginInvoke(new Action(()=>fixture.Close()));if(fixtureThread!=null)fixtureThread.Join(2000);}
 public static IntPtr Find(uint wanted,bool palette){IntPtr found=IntPtr.Zero;EnumWindows((window,p)=>{uint process;GetWindowThreadProcessId(window,out process);if(process==wanted){var name=new StringBuilder(128);GetClassNameW(window,name,128);var title=new StringBuilder(256);GetWindowTextW(window,title,256);if(name.ToString()=="Window Class"&&((!palette&&title.ToString()=="FastShot")||(palette&&title.ToString()=="FastShot \u2014 \u0418\u043d\u0441\u0442\u0440\u0443\u043c\u0435\u043d\u0442\u044b"&&IsWindowVisible(window)))){found=window;return false;}}return true;},IntPtr.Zero);return found;}
 public static void Move(int x,int y){SetCursorPos(x,y);}
 public static CURSORINFO Cursor(){var result=new CURSORINFO{Size=Marshal.SizeOf(typeof(CURSORINFO))};if(!GetCursorInfo(ref result))throw new Exception("GetCursorInfo failed");return result;}
 public static int BrushSize(){var cursor=Cursor();if((cursor.Flags&1)==0)throw new Exception("Brush cursor is hidden");ICONINFO icon;if(!GetIconInfo(cursor.Cursor,out icon))throw new Exception("GetIconInfo failed");try{BITMAP bitmap;if(GetObjectW(icon.Color,Marshal.SizeOf(typeof(BITMAP)),out bitmap)==0)throw new Exception("Cursor has no color bitmap");if(icon.IsIcon!=0||bitmap.Width!=bitmap.Height||bitmap.Width!=icon.HotX*2+1||icon.HotX!=icon.HotY)throw new Exception("Cursor hotspot is not centered on the brush");return bitmap.Width;}finally{DeleteObject(icon.Mask);DeleteObject(icon.Color);}}
 public static void CheckIndependentCursor(IntPtr window){uint process;uint threadId=GetWindowThreadProcessId(window,out process);IntPtr thread=OpenThread(2,false,threadId);if(thread==IntPtr.Zero)throw new Exception("Cannot open test UI thread");bool suspended=false;try{var before=Cursor();if(SuspendThread(thread)==uint.MaxValue)throw new Exception("Cannot suspend test UI thread");suspended=true;for(int step=1;step<=8;step++){int x=500+step*8,y=300+step*3;SetCursorPos(x,y);Thread.Sleep(15);var after=Cursor();if((after.Flags&1)==0||after.Cursor!=before.Cursor||after.Position.X!=x||after.Position.Y!=y)throw new Exception("Native brush cursor did not track the pointer while UI was stalled");}}finally{if(suspended)ResumeThread(thread);CloseHandle(thread);}}
 public static void Click(int x,int y){Move(x,y);Thread.Sleep(60);mouse_event(2,0,0,0,UIntPtr.Zero);Thread.Sleep(40);mouse_event(4,0,0,0,UIntPtr.Zero);}
 public static POINT PalettePoint(IntPtr window,int x,int y){double scale=GetDpiForWindow(window)/96.0;POINT point=new POINT{X=(int)(x*scale),Y=(int)(y*scale)};ClientToScreen(window,ref point);return point;}
 private static void MoveUncoalesced(int x,int y){
  using(var permit=InputPermit(false)){
   CheckInput();int left=GetSystemMetrics(76),top=GetSystemMetrics(77),width=GetSystemMetrics(78),height=GetSystemMetrics(79);
   int absoluteX=(int)Math.Max(0,Math.Min(65535,((2L*(x-left)+1)*65536)/(2L*width)));
   int absoluteY=(int)Math.Max(0,Math.Min(65535,((2L*(y-top)+1)*65536)/(2L*height)));
   var input=new INPUT{Data=new INPUTDATA{Mouse=new MOUSEINPUT{X=absoluteX,Y=absoluteY,Flags=0xe001,Extra=new UIntPtr(0x46535431u)}}};
   if(SendInput(1,new[]{input},Marshal.SizeOf(typeof(INPUT)))!=1)throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
  }
 }
 public static void Approach(int x,int y){var start=Cursor().Position;for(int step=1;step<=8;step++){MoveUncoalesced(start.X+(x-start.X)*step/8,start.Y+(y-start.Y)*step/8);Thread.Sleep(8);}}
 public static void PaletteClick(IntPtr window,int x,int y){
  var point=PalettePoint(window,x,y);var start=Cursor().Position;
  // Follow a physical pointer path. Teleporting to the previous client position
  // can suppress winit's CursorMoved after CursorLeft, leaving egui without a position.
  var approach=new POINT{X=point.X+(start.X>point.X?4:-4),Y=point.Y+(start.Y>point.Y?4:-4)};
  for(int step=1;step<=8;step++){MoveUncoalesced(start.X+(approach.X-start.X)*step/8,start.Y+(approach.Y-start.Y)*step/8);Thread.Sleep(8);}
  MoveUncoalesced(point.X,point.Y);
  Click(point.X,point.Y);
 }
 public static void Drag(int x,int y,int endX,int endY){Move(x,y);Thread.Sleep(50);var target=WindowAt(x,y);mouse_event(2,0,0,0,UIntPtr.Zero);try{bool captured=false;for(int poll=0;poll<50;poll++){CheckInput();if(MouseCapture(target)!=IntPtr.Zero){captured=true;break;}Thread.Sleep(10);}if(!captured)throw new Exception("The drag target did not capture the pressed mouse button");for(int step=1;step<=20;step++){Move(x+(endX-x)*step/20,y+(endY-y)*step/20);Thread.Sleep(12);}}finally{mouse_event(4,0,0,0,UIntPtr.Zero);}}
 public sealed class WindowDragEvidence {public POINT PointerAtStart,PointerAtEnd;public RECT WindowAtStart;public int ExpectedLeft,ExpectedTop;}
 public static WindowDragEvidence LastWindowDrag;
 public static void DragWindow(IntPtr window,int gripX,int gripY,int left,int top){
  var grip=PalettePoint(window,gripX,gripY);RECT original;if(!GetWindowRect(window,out original))throw new Exception("Cannot read palette before drag");
  Move(grip.X,grip.Y);Thread.Sleep(70);mouse_event(2,0,0,0,UIntPtr.Zero);
  try {
   uint process;uint thread=GetWindowThreadProcessId(window,out process);bool moving=false;
   for(int step=0;step<100;step++){
    CheckInput();var info=new GUIINFO{Size=Marshal.SizeOf(typeof(GUIINFO))};
    if(!GetGUIThreadInfo(thread,ref info))throw new Exception("Cannot inspect native drag state");
    if((info.Flags&2)!=0&&info.MoveSize==window){moving=true;break;}
    Move(grip.X+(left<original.Left?-1:1)*Math.Min(step+1,64),grip.Y);Thread.Sleep(20);
   }
   if(!moving)throw new Exception("Windows did not enter its native window-drag loop");
   RECT started;if(!GetWindowRect(window,out started))throw new Exception("Cannot read native drag origin");
   var cursor=Cursor().Position;var end=new POINT{X=cursor.X+left-started.Left,Y=cursor.Y+top-started.Top};
   LastWindowDrag=new WindowDragEvidence{PointerAtStart=cursor,PointerAtEnd=end,WindowAtStart=started,ExpectedLeft=left,ExpectedTop=top};
   for(int step=1;step<=20;step++){Move(cursor.X+(end.X-cursor.X)*step/20,cursor.Y+(end.Y-cursor.Y)*step/20);Thread.Sleep(12);}
  } finally {mouse_event(4,0,0,0,UIntPtr.Zero);}
 }
 public static void Escape(){keybd_event(27,0,0,UIntPtr.Zero);keybd_event(27,0,2,UIntPtr.Zero);}
 public static bool ActivateFixture(){keybd_event(18,0,0,UIntPtr.Zero);keybd_event(18,0,2,UIntPtr.Zero);return SetForegroundWindow(FixtureWindow);}
 public static Color Pixel(int x,int y){using(var image=new Bitmap(1,1)){using(var g=Graphics.FromImage(image))g.CopyFromScreen(x,y,0,0,new Size(1,1));return image.GetPixel(0,0);}}
 [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
 [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window,IntPtr dc);
 [DllImport("gdi32.dll",SetLastError=true)] static extern bool BitBlt(IntPtr target,int x,int y,int width,int height,IntPtr source,int sourceX,int sourceY,uint operation);
 public static Color PixelComposite(int x,int y){using(var image=new Bitmap(1,1)){using(var g=Graphics.FromImage(image)){var target=g.GetHdc();var source=GetDC(IntPtr.Zero);try{if(!BitBlt(target,0,0,1,1,source,x,y,0x40cc0020u))throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());}finally{ReleaseDC(IntPtr.Zero,source);g.ReleaseHdc(target);}}return image.GetPixel(0,0);}}
 public static void Screenshot(string path){using(var image=new Bitmap(1040,620)){using(var g=Graphics.FromImage(image))g.CopyFromScreen(0,0,0,0,image.Size);image.Save(path);}}
 public static void ScreenshotWindow(IntPtr window,string path){RECT rect;GetWindowRect(window,out rect);using(var image=new Bitmap(rect.Right-rect.Left,rect.Bottom-rect.Top)){using(var g=Graphics.FromImage(image))g.CopyFromScreen(rect.Left,rect.Top,0,0,image.Size);image.Save(path);}}
}
'@
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskOutput=Join-Path $taskRoot ('artifacts\detach-verification\'+[Guid]::NewGuid().ToString('N'))
$taskConfig=Join-Path $taskOutput 'config'
$taskPng=Join-Path $taskOutput 'screenshots'
[void](New-Item -ItemType Directory -Path $taskConfig -Force)
$taskOldConfig=$env:FASTSHOT_CONFIG_DIR
$taskProcess=$null
function Wait-Until([scriptblock]$Condition,[string]$Description) {
    $taskDeadline=[DateTime]::UtcNow.AddSeconds(12)
    do {$taskInteractiveSession.RequireActive();if (& $Condition) {return};Start-Sleep -Milliseconds 70} while([DateTime]::UtcNow -lt $taskDeadline)
    throw "Timed out: $Description"
}
function Wait-SavedPng([int]$Count) {
    Wait-Until {
        $files=@(Get-ChildItem -LiteralPath $taskPng -Filter '*.png' -File -ErrorAction SilentlyContinue)
        if($files.Count -ne $Count){return $false}
        try{foreach($file in $files){$stream=[IO.File]::Open($file.FullName,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::None);$stream.Dispose()};return $true}catch{return $false}
    } 'the complete current-frame PNG'
    if($taskProcess.HasExited){throw 'Saving a live frame closed the capture'}
}
function Close-TestCapture {
    [void][DetachProbe]::PostMessageW($taskWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    if(-not $taskProcess.WaitForExit(7000)){throw 'The test capture did not close after the explicit close request'}
    if($taskProcess.ExitCode -ne 0){throw "Test capture failed: $($taskProcess.ExitCode)"}
}
$taskInteractiveSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskInteractiveSession ([DetachProbe])
$taskAttemptRoot=$taskOutput
try {
Invoke-InteractiveScenario $taskInteractiveSession 'Detach: рисование, заморозка и сохранение' 'Тест проверит управление окнами, курсор, полный экран и восстановление прежней рамки.' {
    $taskOutput=Join-Path $taskAttemptRoot ([Guid]::NewGuid().ToString("N"))
    [void][IO.Directory]::CreateDirectory($taskOutput)
    $taskConfig=Join-Path $taskOutput "config"
    [void][IO.Directory]::CreateDirectory($taskConfig)
    $taskPng=Join-Path $taskOutput "screenshots"
    try {
    $env:FASTSHOT_CONFIG_DIR=$taskConfig
    $taskPreferences=@{autosave=$true;save_directory=$taskPng}
    [IO.File]::WriteAllText((Join-Path $taskConfig 'settings.json'),($taskPreferences|ConvertTo-Json),[Text.UTF8Encoding]::new($false))
    [DetachProbe]::StartFixture()
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo','--detach' -WindowStyle Hidden -PassThru
    $null=$taskProcess.Handle
    Wait-Until { [DetachProbe]::Find($taskProcess.Id,$true) -ne [IntPtr]::Zero } 'floating palette'
    $taskWindow=[DetachProbe]::Find($taskProcess.Id,$false)
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    # Keep the synthetic fixture above unrelated normal windows, below the overlay.
    [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr]::Zero,0,0,1040,620,0x50)
    if (-not [DetachProbe]::IsWindowVisible([DetachProbe]::FixtureWindow)) { throw 'Synthetic fixture is not visible' }
    if (-not [DetachProbe]::ActivateFixture()) { throw 'Synthetic fixture could not be activated' }
    Start-Sleep -Milliseconds 500
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'initial.png'))
    $taskFirst=[DetachProbe]::Pixel(350,200).ToArgb()
    Wait-Until { [DetachProbe]::Pixel(350,200).ToArgb() -ne $taskFirst } 'desktop animation remains live'
    $taskColor=[DetachProbe]::Pixel(350,200)
    if (-not (($taskColor.R -eq 170 -and $taskColor.B -eq 160) -or ($taskColor.R -eq 20 -and $taskColor.B -eq 210))) { throw 'Transparent canvas does not show the synthetic app underneath' }
    Write-Output 'Transparent overlay shows the live, animated application: OK'
    [DetachProbe]::PaletteClick($taskPalette,65,19)
    [DetachProbe]::Move(500,300)
    Start-Sleep -Milliseconds 180
    $taskPenSize=[DetachProbe]::BrushSize()
    $taskPenCursor=[DetachProbe]::Cursor().Cursor
    [DetachProbe]::CheckIndependentCursor($taskWindow)
    Write-Output 'Visible native brush cursor tracks movement while the UI thread is suspended: OK'
    [DetachProbe]::PaletteClick($taskPalette,157,19)
    Start-Sleep -Milliseconds 120
    if ([DetachProbe]::Cursor().Cursor -eq $taskPenCursor -or ([DetachProbe]::Cursor().Flags -band 1) -eq 0) { throw 'Floating controls did not restore a visible regular cursor' }
    [DetachProbe]::Move(500,300)
    Start-Sleep -Milliseconds 150
    if ([DetachProbe]::BrushSize() -le $taskPenSize) { throw 'Highlighter cursor does not reflect its larger stroke width' }
    [DetachProbe]::Drag(300,420,500,420)
    [DetachProbe]::Move(510,450)
    Start-Sleep -Milliseconds 180
    $taskMarker=[DetachProbe]::Pixel(400,420)
    if ($taskMarker.R -lt 200 -or $taskMarker.G -gt 230) { throw 'Highlighter did not paint above the live app' }
    [DetachProbe]::PaletteClick($taskPalette,15,15)
    Start-Sleep -Milliseconds 250
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'after-move.png'))
    Wait-Until { ([DetachProbe]::GetWindowLongPtrW($taskWindow,-20).ToInt64() -band 0x20) -ne 0 } 'Pointer enables mouse passthrough'
    [DetachProbe]::Click(130,92)
    Wait-Until { [DetachProbe]::Clicks -eq 1 } 'underlying button receives the click'
    [DetachProbe]::Escape()
    Wait-Until { [DetachProbe]::Escapes -eq 1 } 'underlying app receives Escape'
    [DetachProbe]::Drag(400,16,450,56)
    Start-Sleep -Milliseconds 150
    $taskRect=New-Object DetachProbe+RECT
    [void][DetachProbe]::GetWindowRect([DetachProbe]::FixtureWindow,[ref]$taskRect)
    if ($taskRect.Left -lt 30 -or $taskRect.Top -lt 20) { throw 'Pointer did not allow dragging the underlying window' }
    [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr]::Zero,0,0,1040,620,0x14)
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'live-move.png'))
    Write-Output 'Separate pointer tool controls underlying windows, clicks, dragging and Escape: OK'
    [DetachProbe]::PaletteClick($taskPalette,65,19)
    Wait-Until { ([DetachProbe]::GetWindowLongPtrW($taskWindow,-20).ToInt64() -band 0x20) -eq 0 } 'brush re-enables drawing'
    [DetachProbe]::FinalFrame()
    Start-Sleep -Milliseconds 180
    $taskFinal=[DetachProbe]::Pixel(350,200)
    if ($taskFinal.G -ne 175) { throw 'Final live frame is not visible' }
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'live-draw.png'))
    [DetachProbe]::PaletteClick($taskPalette,139,43)
    Wait-SavedPng 1
    $taskFiles=@(Get-ChildItem -LiteralPath $taskPng -Filter '*.png' -File)
    if ($taskFiles.Count -ne 1) { throw 'Expected one saved PNG' }
    $taskImage=[Drawing.Bitmap]::new($taskFiles[0].FullName)
    try {
        if ($taskImage.Width -ne 1040 -or $taskImage.Height -ne 620) { throw 'PNG crop changed size' }
        $taskPixel=$taskImage.GetPixel(350,200)
        if ($taskPixel.R -ne 25 -or $taskPixel.G -ne 175 -or $taskPixel.B -ne 95) { throw 'PNG contains the old frozen frame instead of the current desktop' }
        $taskPixel=$taskImage.GetPixel(400,420)
        if ($taskPixel.R -lt 230 -or $taskPixel.G -lt 170 -or $taskPixel.G -gt 200) { throw "Marker was lost or composited twice: $taskPixel" }
        $taskPixel=$taskImage.GetPixel(700,590)
        if ($taskPixel.R -ne 240 -or $taskPixel.G -ne 245 -or $taskPixel.B -ne 251) { throw 'Floating palette leaked into saved PNG' }
    } finally { $taskImage.Dispose() }
    Write-Output 'Save captures the current desktop, composites annotations once and excludes the palette: OK'
    Close-TestCapture
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo','--detach' -WindowStyle Hidden -PassThru
    $null=$taskProcess.Handle
    Wait-Until { [DetachProbe]::Find($taskProcess.Id,$true) -ne [IntPtr]::Zero } 'second live palette'
    $taskWindow=[DetachProbe]::Find($taskProcess.Id,$false)
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    Start-Sleep -Milliseconds 250
    [DetachProbe]::PaletteClick($taskPalette,65,19)
    [DetachProbe]::PaletteClick($taskPalette,19,43)
    Start-Sleep -Milliseconds 250
    if ([DetachProbe]::Find($taskProcess.Id,$true) -ne $taskPalette) { throw 'Freezing replaced or closed the shared palette' }
    if ($taskProcess.HasExited) { throw 'Freezing also closed the capture' }
    [DetachProbe]::OtherFrame()
    Start-Sleep -Milliseconds 250
    $taskFrozen=[DetachProbe]::Pixel(350,200)
    if ($taskFrozen.R -ne 25 -or $taskFrozen.G -ne 175) { throw 'Editor did not freeze the current frame' }
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'frozen-again.png'))
    [DetachProbe]::Move(500,300)
    Start-Sleep -Milliseconds 150
    [void][DetachProbe]::BrushSize()
    [DetachProbe]::CheckIndependentCursor($taskWindow)
    $taskBrushCursor=[DetachProbe]::Cursor().Cursor
    $taskScale=[DetachProbe]::GetDpiForWindow($taskWindow)/96.0
    $taskHover=[DetachProbe]::PalettePoint($taskPalette,19,19)
    [DetachProbe]::Move($taskHover.X,$taskHover.Y)
    Start-Sleep -Milliseconds 150
    if ([DetachProbe]::Cursor().Cursor -eq $taskBrushCursor -or ([DetachProbe]::Cursor().Flags -band 1) -eq 0) { throw 'Frozen toolbar did not restore a visible regular cursor' }
    Write-Output 'Native brush cursor also remains independent in the frozen editor: OK'
    [void][DetachProbe]::PostMessageW($taskWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    if (-not $taskProcess.WaitForExit(5000)) { throw 'Frozen editor did not close' }
    Write-Output 'Detach button freezes the current frame and keeps the editor open: OK'
    # Enter from the demo's 810x435 crop; exporting must expand to the whole canvas.
    [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr]::Zero,0,0,1040,620,0x50)
    if (-not [DetachProbe]::ActivateFixture()) { throw 'Synthetic fixture could not be activated' }
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo' -WindowStyle Hidden -PassThru
    $null=$taskProcess.Handle
    Wait-Until { $taskWindow=[DetachProbe]::Find($taskProcess.Id,$false); $taskWindow -ne [IntPtr]::Zero -and [DetachProbe]::IsWindowVisible($taskWindow) } 'cropped frozen demo'
    $taskWindow=[DetachProbe]::Find($taskProcess.Id,$false)
    [DetachProbe]::Escape()
    Start-Sleep -Milliseconds 200
    Wait-Until { [DetachProbe]::Find($taskProcess.Id,$true) -ne [IntPtr]::Zero } 'shared palette for cropped selection'
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    [DetachProbe]::PaletteClick($taskPalette,19,43)
    Wait-Until { ([DetachProbe]::GetWindowLongPtrW($taskWindow,-20).ToInt64() -band 0x20) -ne 0 } 'detach from cropped selection'
    Start-Sleep -Milliseconds 250
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    [DetachProbe]::PaletteClick($taskPalette,139,43)
    Wait-SavedPng 2
    $taskFiles=@(Get-ChildItem -LiteralPath $taskPng -Filter '*.png' -File | Sort-Object LastWriteTimeUtc)
    if ($taskFiles.Count -ne 2) { throw 'Expected a second saved PNG after entering from the crop' }
    $taskImage=[Drawing.Bitmap]::new($taskFiles[-1].FullName)
    try {
        if ($taskImage.Width -ne 1040 -or $taskImage.Height -ne 620) { throw 'Detach still exports the previous selected crop' }
        $taskPixel=$taskImage.GetPixel(1000,600)
        if ($taskPixel.R -ne 240 -or $taskPixel.G -ne 245 -or $taskPixel.B -ne 251) { throw 'The area outside the previous crop is missing or contaminated' }
    } finally { $taskImage.Dispose() }
    Write-Output 'Entering Detach from a small crop saves the full screen, including pixels outside that crop: OK'
    Close-TestCapture
    # Explicitly leaving Detach restores the original 810x435 region and its offset.
    [DetachProbe]::FinalFrame()
    [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr]::Zero,0,0,1040,620,0x50)
    if (-not [DetachProbe]::ActivateFixture()) { throw 'Synthetic fixture could not be activated' }
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo' -WindowStyle Hidden -PassThru
    $null=$taskProcess.Handle
    Wait-Until { $taskWindow=[DetachProbe]::Find($taskProcess.Id,$false); $taskWindow -ne [IntPtr]::Zero -and [DetachProbe]::IsWindowVisible($taskWindow) } 'demo for restoring selection'
    $taskWindow=[DetachProbe]::Find($taskProcess.Id,$false)
    [DetachProbe]::Escape()
    Start-Sleep -Milliseconds 200
    Wait-Until { [DetachProbe]::Find($taskProcess.Id,$true) -ne [IntPtr]::Zero } 'shared palette before restoring selection'
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    [DetachProbe]::PaletteClick($taskPalette,19,43)
    Wait-Until { ([DetachProbe]::GetWindowLongPtrW($taskWindow,-20).ToInt64() -band 0x20) -ne 0 } 'live editor before restoring selection'
    Start-Sleep -Milliseconds 250
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    [DetachProbe]::PaletteClick($taskPalette,19,43)
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'before-restored-selection-check.png'))
    Wait-Until { ([DetachProbe]::GetWindowLongPtrW($taskWindow,-20).ToInt64() -band 0x20) -eq 0 } 'restored frozen selection'
    Start-Sleep -Milliseconds 150
    [DetachProbe]::PaletteClick($taskPalette,139,43)
    if (-not $taskProcess.WaitForExit(7000)) { throw 'Saving the restored crop did not close the capture' }
    if ($taskProcess.ExitCode -ne 0) { throw 'Saving the restored crop failed' }
    $taskFiles=@(Get-ChildItem -LiteralPath $taskPng -Filter '*.png' -File | Sort-Object LastWriteTimeUtc)
    if ($taskFiles.Count -ne 3) { throw 'Expected a third saved PNG for the restored region' }
    $taskImage=[Drawing.Bitmap]::new($taskFiles[-1].FullName)
    try {
        if ($taskImage.Width -ne 810 -or $taskImage.Height -ne 435) { throw 'The previous crop size was not restored' }
        $taskPixel=$taskImage.GetPixel(260,100)
        if ($taskPixel.R -ne 25 -or $taskPixel.G -ne 175 -or $taskPixel.B -ne 95) { throw 'The previous crop position was not restored on the fresh frame' }
    } finally { $taskImage.Dispose() }
    Write-Output 'Leaving Detach restores the previous selection size and position on the fresh desktop: OK'
    Write-Output "Verification artifacts: $taskOutput"
    }
    finally {
    if ($taskProcess -and -not $taskProcess.HasExited) { $taskWindow=[DetachProbe]::Find($taskProcess.Id,$false); if($taskWindow -ne [IntPtr]::Zero){[void][DetachProbe]::PostMessageW($taskWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)};if(-not $taskProcess.WaitForExit(2000)){$taskProcess.Kill();$taskProcess.WaitForExit()} }
    [DetachProbe]::StopFixture()
    $env:FASTSHOT_CONFIG_DIR=$taskOldConfig
    }
}
}
finally { $taskInteractiveSession.Dispose(); Save-InteractiveTestReport $taskInteractiveSession }
