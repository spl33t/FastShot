param([switch]$TestCleanup)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Initialize-InteractiveTestGate
function Assert-Input([bool]$Value,[string]$Failure) { if(-not $Value){throw $Failure} }
$inputEmpty=New-Object FastShot.Testing.InputActivity
$inputEmpty.Mouse(0,0,0,$false)
$inputEmpty.Keyboard(255)
Assert-Input ($null -eq $inputEmpty.Reason) 'An empty device packet was treated as interference'
Assert-Input ($inputEmpty.IsTestInput(0x46535431)) 'Test input marker was not recognized'
Assert-Input (-not $inputEmpty.IsTestInput(0)) 'Unmarked physical input was ignored'
Assert-Input ($inputEmpty.IgnoredTestPackets -eq 1) 'Injected packet accounting is incorrect'
foreach($inputCase in @('motion','button','absolute','keyboard')) {
 $inputSeen=New-Object FastShot.Testing.InputActivity
 switch($inputCase){
  motion {$inputSeen.Mouse(1,0,0,$false)}
  button {$inputSeen.Mouse(0,0,1,$false)}
  absolute {$inputSeen.Mouse(0,0,0,$true)}
  keyboard {$inputSeen.Keyboard(65)}
 }
 Assert-Input ($null -ne $inputSeen.Reason) "Input was not detected: $inputCase"
 $inputFirst=$inputSeen.Reason
 $inputSeen.Keyboard(66)
 Assert-Input ($inputSeen.Reason -eq $inputFirst) 'The first interference source was overwritten'
}
$inputInterference=New-Object FastShot.Testing.TestInterferenceException('mouse')
$inputEnvironment=New-Object FastShot.Testing.TestEnvironmentException('monitor failed',$null)
Assert-Input ([FastShot.Testing.InteractiveTestSession]::FailureStatus($inputInterference) -eq 'interrupted') 'Physical input was classified as an app failure'
Assert-Input ([FastShot.Testing.InteractiveTestSession]::FailureStatus([OperationCanceledException]::new()) -eq 'cancelled') 'Cancel was classified as an app failure'
Assert-Input ([FastShot.Testing.InteractiveTestSession]::FailureStatus($inputEnvironment) -eq 'invalid') 'A broken observer was classified as an app failure'
Assert-Input ([FastShot.Testing.InteractiveTestSession]::FailureStatus([Exception]::new('assertion failed')) -eq 'failed') 'An actual failed assertion was suppressed'
$inputOwned=New-Object FastShot.Testing.InjectedInputState
Assert-Input (-not $inputOwned.AllowKeyRelease(17,$null)) 'Cleanup would release a key the test did not press'
Assert-Input ($inputOwned.FilterMouseRelease(4,$null) -eq 0) 'Cleanup would release an unrelated mouse button'
$inputOwned.Key(17,$true)
$inputOwned.Mouse(2)
Assert-Input ($inputOwned.IsHeld -and $inputOwned.AllowKeyRelease(17,$null)) 'Test-owned keys were not tracked'
Assert-Input ($inputOwned.FilterMouseRelease(4,$null) -eq 4) 'Test-owned mouse button was not tracked'
$inputPhysical=New-Object FastShot.Testing.InputActivity
$inputPhysical.Keyboard(17)
$inputPhysical.Mouse(0,0,1,$false)
Assert-Input (-not $inputOwned.AllowKeyRelease(17,$inputPhysical)) 'Cleanup would release a physically held key'
Assert-Input ($inputOwned.FilterMouseRelease(4,$inputPhysical) -eq 0) 'Cleanup would release a physically held mouse button'
$inputPhysical.Keyboard(17,$true)
$inputPhysical.Mouse(0,0,2,$false)
Assert-Input ($inputOwned.AllowKeyRelease(17,$inputPhysical)) 'A physical key release was not tracked'
$inputOwned.Key(17,$false)
$inputOwned.Mouse(4)
Assert-Input (-not $inputOwned.IsHeld) 'Balanced test input was left pressed'
Write-Output 'Input integrity checks: device activity, empty packets, first source, interrupted/cancelled/invalid/failed: OK'
Write-Output 'Owned input checks: only test-owned keys/buttons are released; physical holds are preserved: OK'

if($TestCleanup){
 $inputSource=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
 $inputMatch=[regex]::Match($inputSource,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
 Add-Type -AssemblyName System.Windows.Forms
 Add-Type -AssemblyName System.Drawing
 Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $inputMatch.Groups[1].Value
 Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public static class InputStateProbe { [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int key); }'
 $inputSession=New-InteractiveTestSession
 Connect-InteractiveInputGuard $inputSession ([DetachProbe])
 try {
  $inputSession.WaitForStart('Остановка теста: освобождение клавиш и мыши', 'Тест кратко нажмёт Ctrl и левую кнопку в пустом учебном окне, затем проверит их освобождение при остановке.')
  [DetachProbe]::StartFixture()
  if(-not [DetachProbe]::ActivateFixture()){throw 'Cannot activate the fixture'}
  [DetachProbe]::Move(600,300)
  [DetachProbe]::keybd_event(17,0,0,[UIntPtr]::Zero)
  [DetachProbe]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
  if(([InputStateProbe]::GetAsyncKeyState(17) -band 0x8000) -eq 0 -or ([InputStateProbe]::GetAsyncKeyState(1) -band 0x8000) -eq 0){throw 'Synthetic input did not become pressed'}
  $inputStop=[FastShot.Testing.TestInterferenceException]::new('контрольная остановка самого теста')
  $null=$inputSession.ClassifyFailure($inputStop)
  Start-Sleep -Milliseconds 80
  if(([InputStateProbe]::GetAsyncKeyState(17) -band 0x8000) -ne 0 -or ([InputStateProbe]::GetAsyncKeyState(1) -band 0x8000) -ne 0){throw 'Test input remained pressed after interruption'}
  $inputSession.ReadyForRetry()
  $inputSession.RequestStop()
  $inputFrozen=$inputSession.Snapshot().Status
  Start-Sleep -Milliseconds 300
  Assert-Input ($inputSession.Snapshot().Status -eq $inputFrozen -and -not $inputSession.IsActive) 'Manual stop or frozen clock is broken'
  [DetachProbe]::StopFixture()
  $inputSession.RequestRestart()
  $inputSession.WaitForAttempt()
  Start-Sleep -Milliseconds 150
  $inputSession.CompleteCase()
  Write-Output 'Controlled interruption releases Ctrl/mouse; manual stop freezes time; restart starts a fresh attempt: OK'
 } catch { throw $inputSession.ClassifyFailure($_.Exception.GetBaseException()) }
 finally { [DetachProbe]::StopFixture(); $inputSession.Dispose(); Save-InteractiveTestReport $inputSession }
}
