$ErrorActionPreference = 'Stop'
if (-not $env:ARTIFACT_DIRECTORY -or -not $env:SOURCE_COMMIT -or -not $env:RELEASE_VERSION) {
    throw 'Release package metadata is missing'
}
$directory = $env:ARTIFACT_DIRECTORY
$runUrl = "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID"
$buildInfo = [ordered]@{
    repository = $env:GITHUB_REPOSITORY
    tag = $env:RELEASE_TAG
    version = $env:RELEASE_VERSION
    source_commit = $env:SOURCE_COMMIT
    workflow_commit = $env:GITHUB_WORKFLOW_SHA
    workflow = $env:GITHUB_WORKFLOW_REF
    run_url = $runUrl
    run_attempt = $env:GITHUB_RUN_ATTEMPT
    runner_os = $env:RUNNER_OS
    rustc = (rustc --version).Trim()
    target = 'x86_64-pc-windows-msvc'
}
$utf8 = New-Object System.Text.UTF8Encoding -ArgumentList $false
$infoPath = Join-Path $directory 'BUILD_INFO.json'
[IO.File]::WriteAllText($infoPath,($buildInfo | ConvertTo-Json),$utf8)
$infoHash = (Get-FileHash -LiteralPath $infoPath -Algorithm SHA256).Hash.ToLowerInvariant()
Add-Content -LiteralPath (Join-Path $directory 'SHA256SUMS.txt') -Value "$infoHash  BUILD_INFO.json" -Encoding ASCII

$expected = @('FastShot.exe',"FastShot-v$env:RELEASE_VERSION-windows-x64.zip",'THIRD_PARTY_NOTICES.txt','BUILD_INFO.json')
$lines = [IO.File]::ReadAllLines((Join-Path $directory 'SHA256SUMS.txt'))
if ($lines.Count -ne $expected.Count) { throw 'Unexpected checksum manifest size' }
$checked = @()
foreach ($line in $lines) {
    if ($line -notmatch '^([0-9a-f]{64})  (.+)$') { throw 'Invalid checksum manifest line' }
    $hash, $name = $Matches[1], $Matches[2]
    if ($name -notin $expected -or $name -in $checked) { throw 'Unexpected or duplicate release asset' }
    if ((Get-FileHash -LiteralPath (Join-Path $directory $name)).Hash.ToLowerInvariant() -ne $hash) { throw "Checksum mismatch: $name" }
    $checked += $name
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead((Join-Path $directory "FastShot-v$env:RELEASE_VERSION-windows-x64.zip"))
try {
    if (($archive.Entries.FullName | Sort-Object) -join ',' -ne 'FastShot.exe,README.txt,THIRD_PARTY_NOTICES.txt') { throw 'Unexpected ZIP contents' }
    $stream = $archive.GetEntry('FastShot.exe').Open()
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $zipHash = ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-','') }
    finally { $sha.Dispose(); $stream.Dispose() }
    if ($zipHash -ne (Get-FileHash -LiteralPath (Join-Path $directory 'FastShot.exe')).Hash) { throw 'ZIP executable differs from the release executable' }
} finally { $archive.Dispose() }

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$dumpbin = & $vswhere -latest -products '*' -find 'VC/Tools/MSVC/**/bin/Hostx64/x64/dumpbin.exe' | Select-Object -First 1
if (-not $dumpbin) { throw 'dumpbin was not found' }
$dependencies = & $dumpbin /dependents (Join-Path $directory 'FastShot.exe')
if ($LASTEXITCODE -ne 0) { throw 'Could not inspect the executable dependencies' }
if ($dependencies -match 'VCRUNTIME|MSVCP|api-ms-win-crt') { throw 'The portable executable requires a dynamic C/C++ runtime' }

$changelog = [IO.File]::ReadAllText((Join-Path (Get-Location) 'CHANGELOG.md'))
$section = [regex]::Match($changelog,('(?ms)^## v' + [regex]::Escape($env:RELEASE_VERSION) + '[^\r\n]*\r?\n(.*?)(?=^## |\z)'))
if (-not $section.Success) { throw 'The release version is missing from CHANGELOG.md' }
[IO.File]::WriteAllText((Join-Path $directory 'RELEASE_NOTES.md'),$section.Groups[1].Value.Trim(),$utf8)
Write-Output "Verified the portable package, ZIP, checksums and source commit $env:SOURCE_COMMIT"
