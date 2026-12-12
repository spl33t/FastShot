# Background checks for the verifier. No applications or input are launched.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
$taskReference = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$taskReferenceSignature = Get-AuthenticodeSignature -LiteralPath $taskReference
if ($taskReferenceSignature.Status -ne 'Valid' -or $taskReferenceSignature.SignatureType -ne 'Authenticode' -or -not $taskReferenceSignature.TimeStamperCertificate) {
    throw 'This check requires the genuine, signed vswhere.exe supplied with Visual Studio Build Tools'
}
$taskRoot = Split-Path -Parent $PSScriptRoot
$taskDirectory = Join-Path $taskRoot ('artifacts\signing-verification\' + [Guid]::NewGuid().ToString('N'))
$taskPayload = Join-Path $taskDirectory 'fixture\lib\app'
[void][IO.Directory]::CreateDirectory($taskPayload)
[IO.File]::WriteAllText((Join-Path $taskDirectory 'TEST_FIXTURE.txt'),'Verifier fixture only: unmodified copies of Microsoft vswhere.exe. Not a FastShot application or release.')
Copy-Item -LiteralPath $taskReference -Destination (Join-Path $taskDirectory 'FastShot-Setup.exe')
foreach ($taskName in @('FastShot.exe','FastShot_ExecutionStub.exe','Squirrel.exe')) {
    Copy-Item -LiteralPath $taskReference -Destination (Join-Path $taskPayload $taskName)
}
$taskPackage = Join-Path $taskDirectory 'FastShot-fixture-full.nupkg'
$taskArchive = [IO.Compression.ZipFile]::Open($taskPackage,[IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($taskName in @('FastShot.exe','FastShot_ExecutionStub.exe','Squirrel.exe')) {
        $taskEntry = $taskArchive.CreateEntry("lib/app/$taskName")
        $taskOutput = $taskEntry.Open()
        $taskInput = [IO.File]::OpenRead((Join-Path $taskPayload $taskName))
        try { $taskInput.CopyTo($taskOutput) } finally { $taskInput.Dispose(); $taskOutput.Dispose() }
    }
} finally { $taskArchive.Dispose() }
& (Join-Path $PSScriptRoot 'verify-release-signatures.ps1') -Directory $taskDirectory -ExpectedSubject $taskReferenceSignature.SignerCertificate.Subject
$taskReport = [IO.File]::ReadAllText((Join-Path $taskDirectory 'SIGNATURES.json')) | ConvertFrom-Json
if (@($taskReport.files).Count -ne 4) { throw 'Expected verification of all four executable roles' }
$taskRejected = $false
try {
    & (Join-Path $PSScriptRoot 'verify-release-signatures.ps1') -Directory $taskDirectory -ExpectedSubject 'CN=FastShot mismatched publisher fixture'
} catch {
    if ($_.Exception.Message -notlike '*publisher differs*') { throw }
    $taskRejected = $true
}
if (-not $taskRejected) { throw 'The verifier accepted the wrong publisher' }
$taskSetup = Join-Path $taskDirectory 'FastShot-Setup.exe'
$taskBytes = [IO.File]::ReadAllBytes($taskSetup)
$taskBytes[512] = $taskBytes[512] -bxor 1
[IO.File]::WriteAllBytes($taskSetup,$taskBytes)
$taskRejected = $false
try {
    & (Join-Path $PSScriptRoot 'verify-release-signatures.ps1') -Directory $taskDirectory -ExpectedSubject $taskReferenceSignature.SignerCertificate.Subject
} catch {
    if ($_.Exception.Message -notlike '*valid embedded Authenticode signature*') { throw }
    $taskRejected = $true
}
if (-not $taskRejected) { throw 'The verifier accepted modified signed bytes' }
[IO.File]::WriteAllText($taskSetup,'FastShot unsigned verifier fixture')
$taskRejected = $false
try { & (Join-Path $PSScriptRoot 'verify-release-signatures.ps1') -Directory $taskDirectory } catch {
    if ($_.Exception.Message -notlike '*valid embedded Authenticode signature*') { throw }
    $taskRejected = $true
}
if (-not $taskRejected) { throw 'The verifier accepted an unsigned file' }
Write-Output 'Trusted signatures, timestamp, publisher mismatch, tampered bytes and unsigned-file rejection: OK'
Write-Output "Verifier fixtures (not a release): $taskDirectory"
