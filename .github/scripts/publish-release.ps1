$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'release-assets.ps1')
$PSNativeCommandUseErrorActionPreference = $false
if ($env:GITHUB_ACTIONS -ne 'true' -or -not $env:GH_TOKEN -or -not $env:GH_REPO) {
    throw 'Release publication requires GitHub Actions and its repository token'
}
$tag = $env:RELEASE_TAG
$directory = $env:ARTIFACT_DIRECTORY
$signatureReport = Join-Path $directory 'SIGNATURES.json'
if ($env:REQUIRE_SIGNING -eq 'true' -and -not (Test-Path -LiteralPath $signatureReport)) {
    throw 'A verified signing report is required before publication'
}
if (Test-Path -LiteralPath $signatureReport) {
    $verifiedPublisher = ([IO.File]::ReadAllText($signatureReport) | ConvertFrom-Json).publisher
    & (Join-Path $PSScriptRoot '../../tools/verify-release-signatures.ps1') -Directory $directory -ExpectedSubject $verifiedPublisher
}
$assetNames = @(Get-FastShotReleaseAssets $directory $env:RELEASE_VERSION -IncludeBuildInfo) + @('SHA256SUMS.txt')
$assets = @($assetNames | ForEach-Object { (Get-Item -LiteralPath (Join-Path $directory $_)).FullName })
function Find-Release {
    # The releases/tags endpoint only returns published releases. Include drafts
    # so a new release can be verified before publication and a retry can reuse it.
    $pagesJson = gh api --paginate --slurp "repos/$env:GH_REPO/releases?per_page=100"
    if ($LASTEXITCODE -ne 0) { throw 'Could not query the existing releases' }
    $pages = ($pagesJson -join "`n") | ConvertFrom-Json
    $matchingReleases = @(foreach ($page in $pages) {
        foreach ($release in $page) {
            if ($release.tag_name -eq $tag) { $release }
        }
    })
    if ($matchingReleases.Count -gt 1) { throw "Multiple releases exist for $tag" }
    if ($matchingReleases.Count -eq 1) { return $matchingReleases[0] }
}

$existing = Find-Release
if ($null -ne $existing) {
    $notes = [string]$existing.body
} else {
    $notes = [IO.File]::ReadAllText((Join-Path $directory 'RELEASE_NOTES.md'))
    # Keep the ID returned by creation: the list endpoint can lag behind a new draft.
    $createFile = Join-Path $env:RUNNER_TEMP 'fastshot-create-release.json'
    $createBody = [ordered]@{ tag_name = $tag; name = "FastShot $tag"; body = $notes; draft = $true; prerelease = ($env:RELEASE_VERSION -match '-') }
    [IO.File]::WriteAllText($createFile,($createBody | ConvertTo-Json),(New-Object System.Text.UTF8Encoding -ArgumentList $false))
    $createdJson = gh api --method POST "repos/$env:GH_REPO/releases" --input $createFile
    if ($LASTEXITCODE -ne 0) { throw 'Could not create the draft release' }
    $existing = ($createdJson -join "`n") | ConvertFrom-Json
    if (-not $existing.id -or $existing.tag_name -ne $tag -or -not $existing.draft) { throw 'Invalid created draft release' }
}

# Replacing existing assets is intentional: a manual run can rebuild an existing tag in Actions.
& gh release upload $tag @assets --clobber --repo $env:GH_REPO
if ($LASTEXITCODE -ne 0) { throw 'Release asset upload failed' }
$remoteJson = gh api "repos/$env:GH_REPO/releases/$($existing.id)"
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
$signingDescription = if (Test-Path -LiteralPath $signatureReport) { 'Authenticode signatures and timestamps verified; see SIGNATURES.json.' } else { 'This build is not Authenticode-signed; Windows SmartScreen warnings may appear.' }
$notes = [regex]::Replace($notes,'(?s)\s*<!-- fastshot-actions-build:start -->.*?<!-- fastshot-actions-build:end -->','').TrimEnd()
$provenance = @"


<!-- fastshot-actions-build:start -->
### GitHub Actions build

Windows x64 binaries were built and tested by [GitHub Actions]($runUrl).
Source commit: [$env:SOURCE_COMMIT]($env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/commit/$env:SOURCE_COMMIT).
See BUILD_INFO.json and SHA256SUMS.txt for build details and checksums.
$signingDescription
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
- Windows x64 installer, Velopack feed and update package, dependency notices, build provenance and SHA-256 verified.
"@ >> $env:GITHUB_STEP_SUMMARY
