param(
    [Parameter(Mandatory=$true)][int]$ProcessId,
    [ValidateSet('Screenshot','Click','Drag','Close')][string]$Action = 'Screenshot',
    [int]$X = 0, [int]$Y = 0, [int]$EndX = 0, [int]$EndY = 0,
    [string]$OutputPath = (Join-Path $PSScriptRoot '..\artifacts\editor.png')
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ScreenTextUiProbe {
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
 [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out RECT rect);
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr wp, IntPtr lp);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref POINT point);
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
}
'@
[void][ScreenTextUiProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$screenTextProcess = Get-Process -Id $ProcessId
if ($screenTextProcess.ProcessName -ne 'fastshot') { throw 'This probe only targets FastShot.exe' }
$screenTextWindow = $screenTextProcess.MainWindowHandle
if ($screenTextWindow -eq 0) { throw 'Editor window not found' }
[void][ScreenTextUiProbe]::SetForegroundWindow($screenTextWindow)
$screenTextScale = [ScreenTextUiProbe]::GetDpiForWindow($screenTextWindow) / 96.0
function Set-ScreenTextPointer([int]$pointerX, [int]$pointerY) {
    $screenTextPoint = New-Object ScreenTextUiProbe+POINT
    $screenTextPoint.X = [int]($pointerX * $screenTextScale)
    $screenTextPoint.Y = [int]($pointerY * $screenTextScale)
    [void][ScreenTextUiProbe]::ClientToScreen($screenTextWindow, [ref]$screenTextPoint)
    [void][ScreenTextUiProbe]::SetCursorPos($screenTextPoint.X, $screenTextPoint.Y)
}
switch ($Action) {
    'Close' { [void][ScreenTextUiProbe]::PostMessageW($screenTextWindow, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
    'Click' {
        Set-ScreenTextPointer $X $Y
        Start-Sleep -Milliseconds 80
        [ScreenTextUiProbe]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
        [ScreenTextUiProbe]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    }
    'Drag' {
        Set-ScreenTextPointer $X $Y
        Start-Sleep -Milliseconds 80
        [ScreenTextUiProbe]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
        for ($screenTextStep = 1; $screenTextStep -le 12; $screenTextStep++) {
            Set-ScreenTextPointer ([int]($X + ($EndX-$X) * $screenTextStep / 12)) ([int]($Y + ($EndY-$Y) * $screenTextStep / 12))
            Start-Sleep -Milliseconds 30
        }
        [ScreenTextUiProbe]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    }
    'Screenshot' {
        $screenTextRect = New-Object ScreenTextUiProbe+RECT
        [void][ScreenTextUiProbe]::GetWindowRect($screenTextWindow, [ref]$screenTextRect)
        $screenTextBitmap = New-Object System.Drawing.Bitmap(($screenTextRect.Right-$screenTextRect.Left), ($screenTextRect.Bottom-$screenTextRect.Top))
        $screenTextGraphics = [System.Drawing.Graphics]::FromImage($screenTextBitmap)
        try {
            $screenTextGraphics.CopyFromScreen($screenTextRect.Left, $screenTextRect.Top, 0, 0, $screenTextBitmap.Size)
            $screenTextBitmap.Save([IO.Path]::GetFullPath($OutputPath))
        }
        finally { $screenTextGraphics.Dispose(); $screenTextBitmap.Dispose() }
        [PSCustomObject]@{Id=$ProcessId;Dpi=[ScreenTextUiProbe]::GetDpiForWindow($screenTextWindow);Width=$screenTextRect.Right-$screenTextRect.Left;Height=$screenTextRect.Bottom-$screenTextRect.Top;Path=$OutputPath}
    }
}
