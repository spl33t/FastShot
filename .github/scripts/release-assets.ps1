# The update feed is the authoritative inventory of Velopack packages.
function Get-FastShotReleaseAssets([string]$Directory,[string]$Version,[switch]$IncludeBuildInfo) {
    $feedPath = Join-Path $Directory 'releases.win.json'
    $feed = [IO.File]::ReadAllText($feedPath) | ConvertFrom-Json
    $full = @($feed.Assets | Where-Object { $_.Type -eq 'Full' -and $_.Version -eq $Version })
    if ($full.Count -ne 1 -or $full[0].PackageId -ne 'FastShot') { throw 'Expected one FastShot full update package for this version' }
    $package = $full[0]
    if ($package.FileName -ne "FastShot-$Version-full.nupkg") { throw 'Unexpected Velopack package filename' }
    $packagePath = Join-Path $Directory $package.FileName
    if ($package.Size -ne (Get-Item -LiteralPath $packagePath).Length -or
        $package.SHA256 -ne (Get-FileHash -LiteralPath $packagePath -Algorithm SHA256).Hash) {
        throw 'The Velopack feed does not match the package bytes'
    }
    $names = @('FastShot-Setup.exe',$package.FileName,'releases.win.json','THIRD_PARTY_NOTICES.txt')
    foreach ($optional in @('RELEASES','assets.win.json','SIGNATURES.json')) {
        if (Test-Path -LiteralPath (Join-Path $Directory $optional)) { $names += $optional }
    }
    if ('assets.win.json' -in $names) {
        foreach ($entry in ([IO.File]::ReadAllText((Join-Path $Directory 'assets.win.json')) | ConvertFrom-Json)) {
            if ($entry.RelativeFileName -notin $names) { throw 'Velopack inventory references a missing release asset' }
        }
    }
    if ($IncludeBuildInfo) { $names += 'BUILD_INFO.json' }
    foreach ($name in $names) { [void](Get-Item -LiteralPath (Join-Path $Directory $name) -ErrorAction Stop) }
    $unexpected = @(Get-ChildItem -LiteralPath $Directory -File | Where-Object { $_.Name -notin ($names + @('SHA256SUMS.txt','RELEASE_NOTES.md','BUILD_INFO.json')) })
    if ($unexpected.Count) { throw "Unexpected release files (portable assets are not published): $($unexpected.Name -join ', ')" }
    return $names
}
