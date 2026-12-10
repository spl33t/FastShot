$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if ($env:GITHUB_ACTIONS -ne 'true' -or -not $env:GH_TOKEN -or -not $env:GH_REPO) {
    throw 'Release publication requires GitHub Actions and its repository token'
}
$tag = $env:RELEASE_TAG
$directory = $env:ARTIFACT_DIRECTORY
$assetNames = @('FastShot.exe',"FastShot-v$env:RELEASE_VERSION-windows-x64.zip",'THIRD_PARTY_NOTICES.txt','BUILD_INFO.json','SHA256SUMS.txt')
$assets = @($assetNames | ForEach-Object { (Get-Item -LiteralPath (Join-Path $directory $_)).FullName })
$errorFile = Join-Path $env:RUNNER_TEMP 'fastshot-release-query.txt'
$existingJson = gh api "repos/$env:GH_REPO/releases/tags/$tag" 2> $errorFile
if ($LASTEXITCODE -eq 0) {
    $existing = ($existingJson -join "`n") | ConvertFrom-Json
    $notes = [string]$existing.body
} else {
    if ([IO.File]::ReadAllText($errorFile) -notmatch 'HTTP 404') { throw 'Could not query the existing release' }
    $notes = [IO.File]::ReadAllText((Join-Path $directory 'RELEASE_NOTES.md'))
    $createArguments = @('release','create',$tag,'--repo',$env:GH_REPO,'--verify-tag','--draft','--title',"FastShot $tag",'--notes-file',(Join-Path $directory 'RELEASE_NOTES.md'))
    if ($env:RELEASE_VERSION -match '-') { $createArguments += '--prerelease' }
    & gh @createArguments
    if ($LASTEXITCODE -ne 0) { throw 'Could not create the draft release' }
}

# Replacing existing assets is intentional: a manual run can rebuild an existing tag in Actions.
& gh release upload $tag @assets --clobber --repo $env:GH_REPO
if ($LASTEXITCODE -ne 0) { throw 'Release asset upload failed' }
$remoteJson = gh api "repos/$env:GH_REPO/releases/tags/$tag"
if ($LASTEXITCODE -ne 0) { throw 'Could not verify the uploaded assets' }
$remote = ($remoteJson -join "`n") | ConvertFrom-Json
foreach ($name in $assetNames) {
    $asset = $remote.assets | Where-Object { $_.name -eq $name }
    $localPath = Join-Path $directory $name
    $hash = (Get-FileHash -LiteralPath $localPath).Hash.ToLowerInvariant()
    if (@($asset).Count -ne 1 -or $asset.state -ne 'uploaded' -or $asset.size -ne (Get-Item -LiteralPath $localPath).Length -or $asset.digest -ne "sha256:$hash") {
        throw "The uploaded asset failed verification: $name"
    }
}
$runUrl = "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID"
$notes = [regex]::Replace($notes,'(?s)\s*<!-- fastshot-actions-build:start -->.*?<!-- fastshot-actions-build:end -->','').TrimEnd()
$provenance = @"


<!-- fastshot-actions-build:start -->
### GitHub Actions build

Windows x64 binaries were built and tested by [GitHub Actions]($runUrl).
Source commit: [$env:SOURCE_COMMIT]($env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/commit/$env:SOURCE_COMMIT).
See BUILD_INFO.json and SHA256SUMS.txt for build details and checksums.
<!-- fastshot-actions-build:end -->
"@
$notesFile = Join-Path $env:RUNNER_TEMP 'fastshot-release-notes.md'
$utf8 = New-Object System.Text.UTF8Encoding -ArgumentList $false
[IO.File]::WriteAllText($notesFile,($notes + $provenance),$utf8)
gh release edit $tag --repo $env:GH_REPO --draft=false --notes-file $notesFile
if ($LASTEXITCODE -ne 0) { throw 'Could not publish the release' }
@"
## FastShot $tag

- [Release]($env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/releases/tag/$tag)
- Source: $env:SOURCE_COMMIT
- Rust: $env:RUST_TOOLCHAIN
- Windows x64 executable, ZIP, dependency notices, build provenance and SHA-256 verified.
"@ >> $env:GITHUB_STEP_SUMMARY
