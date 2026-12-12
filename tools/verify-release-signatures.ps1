param(
    [Parameter(Mandatory=$true)][string]$Directory,
    [string]$ExpectedSubject = $env:FASTSHOT_SIGNING_SUBJECT
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$taskDirectory = (Get-Item -LiteralPath $Directory -ErrorAction Stop).FullName
$taskSetup = Join-Path $taskDirectory 'FastShot-Setup.exe'
$taskPackages = @(Get-ChildItem -LiteralPath $taskDirectory -Filter '*-full.nupkg' -File)
if ($taskPackages.Count -ne 1) { throw 'Expected one full update package to verify signatures' }
$taskTemporary = Join-Path (Split-Path -Parent $PSScriptRoot) ('target\signature-verification\' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($taskTemporary)
$taskFiles = @([pscustomobject]@{Path=$taskSetup;Name='FastShot-Setup.exe';OwnPublisher=$true})
$taskArchive = [IO.Compression.ZipFile]::OpenRead($taskPackages[0].FullName)
try {
    foreach ($taskName in @('FastShot.exe','FastShot_ExecutionStub.exe','Squirrel.exe')) {
        $taskEntry = $taskArchive.GetEntry("lib/app/$taskName")
        if (-not $taskEntry) { throw "Missing packaged executable: $taskName" }
        $taskPath = Join-Path $taskTemporary $taskName
        [IO.Compression.ZipFileExtensions]::ExtractToFile($taskEntry,$taskPath)
        $taskFiles += [pscustomobject]@{Path=$taskPath;Name="lib/app/$taskName";OwnPublisher=($taskName -ne 'Squirrel.exe')}
    }
} finally { $taskArchive.Dispose() }
$taskResults = foreach ($taskFile in $taskFiles) {
    $taskSignature = Get-AuthenticodeSignature -LiteralPath $taskFile.Path
    if ($taskSignature.Status -ne 'Valid' -or $taskSignature.SignatureType -ne 'Authenticode' -or -not $taskSignature.SignerCertificate) {
        throw "A valid embedded Authenticode signature is required: $($taskFile.Name) ($($taskSignature.Status))"
    }
    if (-not $taskSignature.TimeStamperCertificate) { throw "A trusted timestamp is required: $($taskFile.Name)" }
    $taskEku = @($taskSignature.SignerCertificate.Extensions | Where-Object { $_.Oid.Value -eq '2.5.29.37' } | ForEach-Object { $_.EnhancedKeyUsages } | ForEach-Object { $_.Value })
    if ('1.3.6.1.5.5.7.3.3' -notin $taskEku) { throw "The signer certificate must permit code signing: $($taskFile.Name)" }
    if (-not $ExpectedSubject) { $ExpectedSubject = $taskSignature.SignerCertificate.Subject }
    if ($taskFile.OwnPublisher -and $taskSignature.SignerCertificate.Subject -ne $ExpectedSubject) {
        throw "The publisher differs from the configured identity: $($taskFile.Name)"
    }
    [ordered]@{
        file = $taskFile.Name
        status = [string]$taskSignature.Status
        subject = $taskSignature.SignerCertificate.Subject
        thumbprint = $taskSignature.SignerCertificate.Thumbprint
        timestamp_authority = $taskSignature.TimeStamperCertificate.Subject
        sha256 = (Get-FileHash -LiteralPath $taskFile.Path -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}
$taskReport = [ordered]@{publisher=$ExpectedSubject;files=@($taskResults)}
[IO.File]::WriteAllText((Join-Path $taskDirectory 'SIGNATURES.json'),($taskReport | ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
Write-Output 'Verified trusted Authenticode signatures and timestamps on the installer, application, launcher and updater.'
