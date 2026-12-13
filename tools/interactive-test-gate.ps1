# Shared by every test that opens real UI, changes focus or sends system input.
function Initialize-InteractiveTestGate {
    if (-not ('FastShot.Testing.InteractiveTestSession' -as [type])) {
        Add-Type -AssemblyName System.Windows.Forms
        Add-Type -AssemblyName System.Drawing
        $gateSource = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'InteractiveTestGate.cs'))
        $gateSource += [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'InteractiveInputMonitor.cs'))
        $gateSource += [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'TestRunState.cs'))
        Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $gateSource
    }
}

function New-InteractiveTestSession {
    Initialize-InteractiveTestGate
    $gateSession = New-Object FastShot.Testing.InteractiveTestSession
    $gateSession.ReportPath = Join-Path (Join-Path $PSScriptRoot '..\artifacts\interactive-test-results') ([Guid]::NewGuid().ToString('N')+'.json')
    return $gateSession
}

function Connect-InteractiveInputGuard([object]$Session, [type]$Probe) {
    $Probe.GetField('InputGuard').SetValue($null, [Delegate]::CreateDelegate([Action], $Session, 'RequireActive'))
    $Probe.GetField('KeyStateChanged').SetValue($null, [Delegate]::CreateDelegate([Action[int,bool]], $Session, 'TrackKey'))
    $Probe.GetField('MouseStateChanged').SetValue($null, [Delegate]::CreateDelegate([Action[uint32]], $Session, 'TrackMouse'))
    $Probe.GetField('AllowKeyRelease').SetValue($null, [Delegate]::CreateDelegate([Func[int,bool]], $Session, 'AllowKeyRelease'))
    $Probe.GetField('FilterMouseRelease').SetValue($null, [Delegate]::CreateDelegate([Func[uint32,uint32]], $Session, 'FilterMouseRelease'))
    $Probe.GetField('InputPermit').SetValue($null, [Delegate]::CreateDelegate([Func[bool,IDisposable]], $Session, 'EnterInput'))
}

function Invoke-InteractiveScenario([object]$Session, [string]$Name, [string]$Description, [scriptblock]$Action) {
    $Session.BeginScenario($Name, $Description)
    while ($true) {
        $Session.WaitForAttempt()
        try {
            $Session.RequireActive()
            & $Action
            $Session.CompleteCase()
            Save-InteractiveTestReport $Session
            return
        }
        catch {
            $classified = $Session.ClassifyFailure($_.Exception.GetBaseException())
            Save-InteractiveTestReport $Session
            if ($Session.IsClosed) { throw $classified }
            Write-Warning $classified.Message
            $Session.ReadyForRetry()
        }
    }
}

# Keep an OS handle to processes we create. Stop never targets a pre-existing app.
function Start-InteractiveProcess {
    param([object]$Session, [string]$FilePath, [string[]]$ArgumentList, [string]$WorkingDirectory, [string]$WindowStyle = 'Hidden', [string]$RedirectStandardOutput, [string]$RedirectStandardError, [switch]$PassThru)
    $Session.RequireActive()
    $launch = @{FilePath=$FilePath; WindowStyle=$WindowStyle; PassThru=$true}
    if ($ArgumentList) { $launch.ArgumentList=$ArgumentList }
    if ($WorkingDirectory) { $launch.WorkingDirectory=$WorkingDirectory }
    if ($RedirectStandardOutput) { $launch.RedirectStandardOutput=$RedirectStandardOutput }
    if ($RedirectStandardError) { $launch.RedirectStandardError=$RedirectStandardError }
    $ownedProcess = Start-Process @launch
    $null = $ownedProcess.Handle
    try { $Session.RegisterProcess($ownedProcess) }
    catch { if (-not $ownedProcess.HasExited) { $ownedProcess.Kill() }; throw }
    if ($PassThru) { return $ownedProcess }
}

function Save-InteractiveTestReport([object]$Session) {
    if ($Session.ReportPath -and $Session.Results.Count) {
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Session.ReportPath))
        $gateReport = [ordered]@{scenarios=@($Session.Results)}
        [IO.File]::WriteAllText($Session.ReportPath, ($gateReport | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
        Write-Output "Interactive test report: $($Session.ReportPath)"
    }
}
