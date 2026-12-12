$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'release-assets.ps1')
if (-not $env:ARTIFACT_DIRECTORY -or -not $env:SOURCE_COMMIT -or -not $env:RELEASE_VERSION) {
    throw 'Release package metadata is missing'
}
$directory = $env:ARTIFACT_DIRECTORY
$expected = @(Get-FastShotReleaseAssets $directory $env:RELEASE_VERSION)
$checksumPath = Join-Path $directory 'SHA256SUMS.txt'
$checked = @()
foreach ($line in [IO.File]::ReadAllLines($checksumPath)) {
    if ($line -notmatch '^([0-9a-f]{64})  (.+)$') { throw 'Invalid checksum manifest line' }
    $hash, $name = $Matches[1], $Matches[2]
    if ($name -notin ($expected + @('BUILD_INFO.json')) -or $name -in $checked) { throw 'Unexpected or duplicate release asset' }
    if ((Get-FileHash -LiteralPath (Join-Path $directory $name)).Hash.ToLowerInvariant() -ne $hash) { throw "Checksum mismatch: $name" }
    $checked += $name
}
if (@($expected | Where-Object { $_ -notin $checked }).Count) { throw 'Release assets are missing from the checksum manifest' }

Add-Type -AssemblyName System.IO.Compression.FileSystem
$packagePath = Join-Path $directory "FastShot-$env:RELEASE_VERSION-full.nupkg"
$archive = [IO.Compression.ZipFile]::OpenRead($packagePath)
$verification = Join-Path (Get-Location) ('target\package-verification\' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($verification)
$executable = Join-Path $verification 'FastShot.exe'
try {
    foreach ($required in @('FastShot.exe','README.txt','THIRD_PARTY_NOTICES.txt','RELEASE_NOTES.md')) {
        if (-not $archive.GetEntry("lib/app/$required")) { throw "Missing installed file: $required" }
    }
    $entry = $archive.GetEntry('lib/app/FastShot.exe')
    [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$executable)
} finally { $archive.Dispose() }
if ($env:REQUIRE_SIGNING -eq 'true' -or (Test-Path -LiteralPath (Join-Path $directory 'SIGNATURES.json'))) {
    & (Join-Path $PSScriptRoot '../../tools/verify-release-signatures.ps1') -Directory $directory
}
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$dumpbin = & $vswhere -latest -products '*' -find 'VC/Tools/MSVC/**/bin/Hostx64/x64/dumpbin.exe' | Select-Object -First 1
if (-not $dumpbin) { throw 'dumpbin was not found' }
$dependencies = & $dumpbin /dependents $executable
if ($LASTEXITCODE -ne 0) { throw 'Could not inspect the installed executable dependencies' }
if ($dependencies -match 'VCRUNTIME|MSVCP|api-ms-win-crt') { throw 'The executable requires a dynamic C/C++ runtime' }

$runUrl = if ($env:GITHUB_ACTIONS -eq 'true') { "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID" } else { $null }
$buildInfo = [ordered]@{
    repository = $env:GITHUB_REPOSITORY
    tag = $env:RELEASE_TAG
    version = $env:RELEASE_VERSION
    source_commit = $env:SOURCE_COMMIT
    source_dirty = [bool](git status --porcelain)
    build_environment = $(if ($env:GITHUB_ACTIONS -eq 'true') { 'GitHub Actions' } else { 'local' })
    workflow_commit = $env:GITHUB_WORKFLOW_SHA
    workflow = $env:GITHUB_WORKFLOW_REF
    run_url = $runUrl
    run_attempt = $env:GITHUB_RUN_ATTEMPT
    runner_os = $env:RUNNER_OS
    rustc = (rustc --version).Trim()
    target = 'x86_64-pc-windows-msvc'
    velopack = (Get-Content -Raw -LiteralPath '.config/dotnet-tools.json' | ConvertFrom-Json).tools.vpk.version
    binary_sha256 = (Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash.ToLowerInvariant()
    signing_status = $(if (Test-Path -LiteralPath (Join-Path $directory 'SIGNATURES.json')) { 'verified' } else { 'unsigned' })
}
$utf8 = New-Object Text.UTF8Encoding -ArgumentList $false
[IO.File]::WriteAllText((Join-Path $directory 'BUILD_INFO.json'),($buildInfo | ConvertTo-Json),$utf8)
$expected = @(Get-FastShotReleaseAssets $directory $env:RELEASE_VERSION -IncludeBuildInfo)
$checksums = foreach ($name in ($expected | Sort-Object)) {
    $hash = (Get-FileHash -LiteralPath (Join-Path $directory $name) -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $name"
}
Set-Content -LiteralPath $checksumPath -Value $checksums -Encoding ASCII
Write-Output "Verified the installer, Velopack feed, update package, checksums and source commit $env:SOURCE_COMMIT"
