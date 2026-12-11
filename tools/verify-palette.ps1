param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
if (@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.CommandLine -match '--capture|--demo|--detach' }).Count) {
    throw 'Leave the existing capture untouched before running synthetic verification'
}
$taskSource=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
$taskMatch=[regex]::Match($taskSource,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
if (-not $taskMatch.Success) { throw 'Synthetic fixture source was not found' }
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $taskMatch.Groups[1].Value
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskOutput=Join-Path $taskRoot ('artifacts\palette-verification\'+[Guid]::NewGuid().ToString('N'))
$taskConfig=Join-Path $taskOutput 'config'
[void](New-Item -ItemType Directory -Path $taskConfig -Force)
$taskOldConfig=$env:FASTSHOT_CONFIG_DIR
$taskProcess=$null
function Wait-Until([scriptblock]$Condition,[string]$Description) {
    $taskDeadline=[DateTime]::UtcNow.AddSeconds(12)
    do {
        $taskInteractiveSession.RequireActive()
        if ($taskProcess.HasExited) { throw "Test process exited: $Description" }
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 60
    } while ([DateTime]::UtcNow -lt $taskDeadline)
    throw "Timed out: $Description"
}
function Window-Rect([IntPtr]$Window) {
    $taskBounds=New-Object DetachProbe+RECT
    if (-not [DetachProbe]::GetWindowRect($Window,[ref]$taskBounds)) { throw 'Cannot get test window bounds' }
    return $taskBounds
}
function Check-Bounds([IntPtr]$Window) {
    $taskBounds=Window-Rect $Window
    if ($taskBounds.Left -lt 0 -or $taskBounds.Top -lt 0 -or $taskBounds.Right -gt 1040 -or $taskBounds.Bottom -gt 620) {
        throw "Palette exceeds the synthetic screen: $($taskBounds|ConvertTo-Json -Compress)"
    }
    return $taskBounds
}
function Check-Anchor([IntPtr]$Window,$Anchor) {
    $taskBounds=Check-Bounds $Window
    if ([Math]::Abs($taskBounds.Left-$Anchor.Left) -gt 3 -or [Math]::Abs($taskBounds.Top-$Anchor.Top) -gt 3) {
        throw "The whole palette lost its dragged anchor: $($taskBounds|ConvertTo-Json -Compress)"
    }
}
function Close-Demo {
    $taskCanvas=[DetachProbe]::Find($taskProcess.Id,$false)
    [void][DetachProbe]::PostMessageW($taskCanvas,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    if (-not $taskProcess.WaitForExit(5000) -or $taskProcess.ExitCode -ne 0) { throw 'Test capture did not close normally' }
}
$taskInteractiveSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskInteractiveSession ([DetachProbe])
$taskAttemptRoot=$taskOutput
try {
Invoke-InteractiveScenario $taskInteractiveSession 'Панель: OCR, перемещение и выбор цвета' 'Тест проверит панель рядом с рамкой, ручное перемещение, Detach и палитру.' {
    $taskOutput=Join-Path $taskAttemptRoot ([Guid]::NewGuid().ToString("N"))
    [void][IO.Directory]::CreateDirectory($taskOutput)
    $taskConfig=Join-Path $taskOutput "config"
    [void][IO.Directory]::CreateDirectory($taskConfig)
    try {
    $env:FASTSHOT_CONFIG_DIR=$taskConfig
    [DetachProbe]::StartFixture()
    [DetachProbe]::FinalFrame()
    [void][DetachProbe]::SetWindowPos([DetachProbe]::FixtureWindow,[IntPtr]::Zero,0,0,1040,620,0x50)
    if (-not [DetachProbe]::ActivateFixture()) { throw 'Cannot activate the synthetic fixture' }
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo' -WindowStyle Hidden -PassThru
    Wait-Until { [DetachProbe]::Find($taskProcess.Id,$true) -ne [IntPtr]::Zero } 'shared palette'
    Start-Sleep -Milliseconds 350
    $taskCanvas=[DetachProbe]::Find($taskProcess.Id,$false)
    $taskCanvasRect=Window-Rect $taskCanvas
    if ($taskCanvasRect.Left -ne 0 -or $taskCanvasRect.Top -ne 0 -or $taskCanvasRect.Right -ne 1040 -or $taskCanvasRect.Bottom -ne 620) {
        throw 'Visual checks require the synthetic demo at 0,0 with size 1040x620'
    }
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    [DetachProbe]::keybd_event(18,0,0,[UIntPtr]::Zero)
    [DetachProbe]::keybd_event(18,0,2,[UIntPtr]::Zero)
    if (-not [DetachProbe]::SetForegroundWindow($taskCanvas)) { throw 'Cannot activate the demo canvas' }
    [DetachProbe]::Escape()
    Start-Sleep -Milliseconds 200
    $taskBounds=Check-Bounds $taskPalette
    if ($taskBounds.Top -lt 535) { throw 'Collapsed palette did not use the free space below the crop' }
    [DetachProbe]::Drag(900,535,900,350)
    Wait-Until { [DetachProbe]::Pixel(200,400).R -lt 180 } 'resized selection before opening OCR'
    Start-Sleep -Milliseconds 250
    [DetachProbe]::PaletteClick($taskPalette,39,39)
    Start-Sleep -Milliseconds 1500
    $taskBounds=Check-Bounds $taskPalette
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'ocr-outside-crop.png'))
    if ($taskBounds.Top -lt 350) { throw "OCR covered the crop despite free space below it: $($taskBounds|ConvertTo-Json -Compress); $taskOutput" }
    Write-Output 'The entire palette, including OCR, uses the free space outside the crop: OK'
    [DetachProbe]::DragWindow($taskPalette,230,15,100,180)
    Start-Sleep -Milliseconds 350
    $taskAnchor=Check-Bounds $taskPalette
    [pscustomobject]@{drag=[DetachProbe]::LastWindowDrag;actual=$taskAnchor;tolerance_px=2} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $taskOutput 'native-drag.json') -Encoding UTF8
    if ([Math]::Abs($taskAnchor.Left-100) -gt 2 -or [Math]::Abs($taskAnchor.Top-180) -gt 2) {
        throw "Native dragging failed: $($taskAnchor|ConvertTo-Json -Compress)"
    }
    [DetachProbe]::PaletteClick($taskPalette,39,39)
    Start-Sleep -Milliseconds 250
    Check-Anchor $taskPalette $taskAnchor
    $taskCollapsed=Window-Rect $taskPalette
    [DetachProbe]::keybd_event(17,0,0,[UIntPtr]::Zero)
    [DetachProbe]::keybd_event(79,0,0,[UIntPtr]::Zero)
    [DetachProbe]::keybd_event(79,0,2,[UIntPtr]::Zero)
    [DetachProbe]::keybd_event(17,0,2,[UIntPtr]::Zero)
    Start-Sleep -Milliseconds 1500
    Check-Anchor $taskPalette $taskAnchor
    $taskExpanded=Window-Rect $taskPalette
    if ($taskExpanded.Bottom -le $taskCollapsed.Bottom+10) { throw 'OCR shortcut did not work while the palette had focus' }
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'dragged-ocr.png'))
    Write-Output 'OCR stays attached when dragged or reopened; keyboard shortcuts work with palette focus: OK'
    [DetachProbe]::PaletteClick($taskPalette,19,43)
    Start-Sleep -Milliseconds 300
    if (([DetachProbe]::GetWindowLongPtrW($taskCanvas,-20).ToInt64() -band 0x20) -eq 0) { throw 'Detach did not enable window control' }
    Check-Anchor $taskPalette $taskAnchor
    [DetachProbe]::PaletteClick($taskPalette,19,43)
    Start-Sleep -Milliseconds 300
    if (([DetachProbe]::GetWindowLongPtrW($taskCanvas,-20).ToInt64() -band 0x20) -ne 0) { throw 'The frozen editor did not return' }
    if ([DetachProbe]::Find($taskProcess.Id,$true) -ne $taskPalette) { throw 'Switching modes replaced the shared palette' }
    $taskReturned=Check-Bounds $taskPalette
    if ($taskReturned.Top -lt 350) { throw 'Returning to frame did not reanchor the palette outside the crop' }
    Write-Output 'Detach preserves manual placement; returning to frame reanchors outside the crop: OK'
    Close-Demo
    $taskSaved=Get-Content -LiteralPath (Join-Path $taskConfig 'settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($null -eq $taskSaved.palette_position) { throw 'Dragged position was not persisted' }
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo' -WindowStyle Hidden -PassThru
    Wait-Until { [DetachProbe]::Find($taskProcess.Id,$true) -ne [IntPtr]::Zero } 'palette in the next capture'
    Start-Sleep -Milliseconds 350
    $taskPalette=[DetachProbe]::Find($taskProcess.Id,$true)
    $taskReopened=Check-Bounds $taskPalette
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'reopened-text-controls.png'))
    [DetachProbe]::PaletteClick($taskPalette,183,15)
    Start-Sleep -Milliseconds 350
    $taskColorBounds=Check-Bounds $taskPalette
    if ($taskColorBounds.Bottom-$taskColorBounds.Top -lt 250) { throw 'The inline color picker is clipped by the small palette window' }
    [DetachProbe]::Screenshot((Join-Path $taskOutput 'inline-color-picker.png'))
    Close-Demo
    # Compare identical Text-tool layouts with and without the saved manual anchor.
    $taskFreshPreferences=Get-Content -LiteralPath (Join-Path $taskConfig 'settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $taskFreshPreferences.palette_position=$null
    [IO.File]::WriteAllText((Join-Path $taskConfig 'settings.json'),($taskFreshPreferences|ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo' -WindowStyle Hidden -PassThru
    Wait-Until { [DetachProbe]::Find($taskProcess.Id,$true) -ne [IntPtr]::Zero } 'clean frame reference'
    Start-Sleep -Milliseconds 350
    $taskReference=Check-Bounds ([DetachProbe]::Find($taskProcess.Id,$true))
    if ([Math]::Abs($taskReference.Left-$taskReopened.Left) -gt 2 -or [Math]::Abs($taskReference.Top-$taskReopened.Top) -gt 2) {
        throw "Saved manual position changed the new frame layout: saved=$($taskReopened|ConvertTo-Json -Compress); clean=$($taskReference|ConvertTo-Json -Compress)"
    }
    Close-Demo
    Write-Output 'The next capture follows its frame, preserving text controls inside the palette: OK'
    Write-Output 'The color picker expands inside the palette and stays within the screen: OK'
    Write-Output "Verification artifacts: $taskOutput"
    }
    finally {
    if ($taskProcess -and -not $taskProcess.HasExited) {
        $taskCanvas=[DetachProbe]::Find($taskProcess.Id,$false)
        if ($taskCanvas -ne [IntPtr]::Zero) { [void][DetachProbe]::PostMessageW($taskCanvas,0x10,[IntPtr]::Zero,[IntPtr]::Zero) }
        if (-not $taskProcess.WaitForExit(2000)) { $taskProcess.Kill(); $taskProcess.WaitForExit() }
    }
    [DetachProbe]::StopFixture()
    $env:FASTSHOT_CONFIG_DIR=$taskOldConfig
    }
}
}
finally { $taskInteractiveSession.Dispose(); Save-InteractiveTestReport $taskInteractiveSession }
