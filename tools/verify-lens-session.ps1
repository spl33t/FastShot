param([string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'),[switch]$TransportOnly)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
$browser='C:\Program Files\Google\Chrome\Application\chrome.exe'
if(-not (Test-Path -LiteralPath $browser)){throw 'The Lens browser test needs Google Chrome'}
$python=(Get-Command python -ErrorAction Stop).Source
$binary=[IO.Path]::GetFullPath($Executable)
$session=New-InteractiveTestSession
function Wait-Lens([scriptblock]$Condition,[string]$Name,[int]$Seconds=45){
 $deadline=[DateTime]::UtcNow.AddSeconds($Seconds)
 do{$session.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 60}while([DateTime]::UtcNow -lt $deadline)
 throw "Timed out: $Name"
}
try{
 Invoke-InteractiveScenario $session 'Google Lens: изображение в браузере' 'Откроется отдельный тестовый профиль Chrome. Проверяется отправка учебной картинки и сохранение сессии при переходе; ваши вкладки и профиль не используются.' {
  $attempt=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot ('..\artifacts\lens-session\'+[Guid]::NewGuid().ToString('N'))))
  [void][IO.Directory]::CreateDirectory($attempt)
  try{
   $prepare=Start-InteractiveProcess -Session $session -FilePath $binary -ArgumentList '--image-search-smoke-check',('"'+(Join-Path $attempt 'bridge')+'"') -RedirectStandardOutput (Join-Path $attempt 'bridge-url.txt') -RedirectStandardError (Join-Path $attempt 'prepare.err') -PassThru
   Wait-Lens {$prepare.HasExited} 'prepare synthetic image page'
   $prepare.WaitForExit()
   if($prepare.ExitCode -ne 0){throw ([IO.File]::ReadAllText((Join-Path $attempt 'prepare.err')))}
   $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$listener.Start();$port=$listener.LocalEndpoint.Port;$listener.Stop()
   $profile=Join-Path $attempt 'chrome-profile'
   $chrome=Start-InteractiveProcess -Session $session -FilePath $browser -ArgumentList ('--user-data-dir="'+$profile+'"'),('--remote-debugging-port='+$port),'--remote-debugging-address=127.0.0.1','--no-first-run','--no-default-browser-check','--disable-background-networking','--disable-component-update','--disable-extensions','--window-size=1100,820','--new-window','data:text/html,%3Ctitle%3EFastShot%20Lens%20test%3C/title%3E' -PassThru
   # Register children created before the browser was assigned to its job too.
   $children=@(Get-CimInstance Win32_Process | Where-Object ParentProcessId -EQ $chrome.Id)
   foreach($child in $children){try{$session.RegisterProcess((Get-Process -Id $child.ProcessId -ErrorAction Stop))}catch [Microsoft.PowerShell.Commands.ProcessCommandException]{}}
   $runnerArgs=@(('"'+(Join-Path $PSScriptRoot 'lens-session-browser.py')+'"'),('--port='+$port),('--attempt="'+$attempt+'"'))
   if($TransportOnly){$runnerArgs+='--local-only'}
   $runner=Start-InteractiveProcess -Session $session -FilePath $python -ArgumentList $runnerArgs -RedirectStandardOutput (Join-Path $attempt 'browser.out') -RedirectStandardError (Join-Path $attempt 'browser.err') -PassThru
   Wait-Lens {$runner.HasExited} 'Google Lens search result in the browser' 60
   $runner.WaitForExit()
   if($runner.ExitCode -eq 3){throw [FastShot.Testing.TestEnvironmentException]::new('Google запросил CAPTCHA в отдельном тестовом профиле. Это не проверка успешного поиска.',$null)}
   if($runner.ExitCode -ne 0){throw ([IO.File]::ReadAllText((Join-Path $attempt 'browser.err')))}
   Write-Output ('Lens browser check: OK; '+$attempt)
  }finally{$session.CleanupAttemptProcesses()}
 }
}finally{$session.Dispose();Save-InteractiveTestReport $session}
