param([switch]$ShowWindow, [switch]$TestRetry)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Initialize-InteractiveTestGate
function Assert-Gate([bool]$Condition,[string]$Message) { if(-not $Condition){throw $Message} }
$state=New-Object FastShot.Testing.TestRunState
$state.Prepare(100)
$state.Tick(5099,0,$false,$true)
Assert-Gate ($state.Phase -eq 'Countdown') 'Initial countdown ran early'
$state.Tick(5100,0,$false,$true)
Assert-Gate ($state.Phase -eq 'Running') 'Initial countdown did not start'
Assert-Gate ($state.Elapsed(5400) -eq 300) 'Running stopwatch is wrong'
$state.Stop(5500,[FastShot.Testing.StopKind]::ExternalInput)
Assert-Gate ($state.Elapsed(9999) -eq 400) 'Stopped stopwatch kept ticking'
$state.ReadyForRetry(5600)
$state.Tick(35599,0,$false,$true)
Assert-Gate ($state.Phase -eq 'RetryWait') 'Retry ran before 30 seconds'
$state.Tick(35600,35000,$false,$true)
Assert-Gate ($state.Phase -eq 'RetryWait') 'User input did not postpone retry'
$state.Tick(64999,35000,$false,$true)
Assert-Gate ($state.Phase -eq 'RetryWait') 'Retry after input ran early'
$state.Tick(65000,35000,$false,$true)
Assert-Gate ($state.Phase -eq 'Running' -and $state.Elapsed(65000) -eq 0) 'Retry did not reset the stopwatch'
$state.Stop(65100,[FastShot.Testing.StopKind]::Manual)
$state.ReadyForRetry(65200)
$state.Tick(999999,0,$false,$true)
Assert-Gate ($state.Phase -eq 'Stopped') 'Manual Stop restarted automatically'
$state.Restart(1000000,$false)
$state.Tick(1005000,0,$true,$true)
Assert-Gate ($state.Phase -eq 'Countdown') 'Held physical input allowed launch'
$state.Tick(1010000,0,$false,$false)
Assert-Gate ($state.Phase -eq 'Countdown') 'Unready worker allowed launch'
$state.Tick(1010000,0,$false,$true)
$state.Pass(1011234)
$state.Tick(1016233,0,$false,$true)
Assert-Gate ($state.Phase -eq 'FinishedNotice' -and $state.Elapsed(2000000) -eq 1234) 'Finished duration or five-second notice changed'
$state.Tick(1016234,0,$false,$true)
Assert-Gate ($state.Phase -eq 'Finished') 'Finished notice did not last five seconds'
$state.Close(2000000)
$state.Tick(3000000,0,$false,$true)
Assert-Gate ($state.Phase -eq 'Closed') 'Close allowed another launch'
Write-Output 'Lifecycle checks: 5s countdown, held input, stop, restart, 30s idle retry, frozen stopwatch and 5s completion: OK'
if ($ShowWindow -or $TestRetry) {
 $session=New-InteractiveTestSession
 $counter=@{attempt=0;firstStart=$null;failedAt=$null;secondStart=$null}
 try {
  Invoke-InteractiveScenario $session 'Самопроверка окна тестов' 'Проверка видимого секундомера. При выбранном TestRetry первый сбой намеренный: повтор через 30 секунд.' {
   $counter.attempt++
   if($counter.attempt -eq 1){$counter.firstStart=[DateTime]::UtcNow}
   if($TestRetry -and $counter.attempt -eq 1){$counter.failedAt=[DateTime]::UtcNow;throw 'Контрольный сбой для проверки повтора через 30 секунд'}
   if($TestRetry){$counter.secondStart=[DateTime]::UtcNow;Assert-Gate (($counter.secondStart-$counter.failedAt).TotalSeconds -ge 30) 'Native retry ran early'}
   $deadline=[DateTime]::UtcNow.AddMilliseconds(1200)
   while([DateTime]::UtcNow -lt $deadline){$session.RequireActive();Start-Sleep -Milliseconds 40}
   Assert-Gate ($session.Snapshot().Status -match '00:01') 'Native stopwatch did not advance'
  }
  Assert-Gate ($session.Results[-1].Status -eq 'passed') 'Native lifecycle did not pass'
  $session.Results | ConvertTo-Json
 } finally {$session.Dispose();Save-InteractiveTestReport $session}
}
