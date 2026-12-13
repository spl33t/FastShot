param(
    [switch]$SkipBuild,
    [switch]$RequireSigning,
    [string]$AzureTrustedSignFile = $env:FASTSHOT_AZURE_SIGNING_METADATA,
    [string]$SignParams = $env:FASTSHOT_SIGN_PARAMS,
    [string]$SignTemplate = $env:FASTSHOT_SIGN_TEMPLATE
)

$ErrorActionPreference = 'Stop'
$fastShotRoot = Split-Path -Parent $PSScriptRoot
$fastShotCargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path -LiteralPath $fastShotCargo)) {
    $fastShotCargo = (Get-Command cargo -ErrorAction Stop).Source
}
$env:Path = (Split-Path -Parent $fastShotCargo) + ';' + $env:Path
Push-Location -LiteralPath $fastShotRoot
try {
    $signingProviders = @(@($AzureTrustedSignFile,$SignParams,$SignTemplate) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    if ($signingProviders.Count -gt 1) { throw 'Configure exactly one signing provider' }
    if ($RequireSigning -and $signingProviders.Count -eq 0) {
        throw 'Publishing requires a trusted signing provider. Configure FASTSHOT_AZURE_SIGNING_METADATA, FASTSHOT_SIGN_PARAMS or FASTSHOT_SIGN_TEMPLATE.'
    }
    if ($RequireSigning -and [string]::IsNullOrWhiteSpace($env:FASTSHOT_SIGNING_SUBJECT)) {
        throw 'Publishing requires FASTSHOT_SIGNING_SUBJECT with the exact certificate subject of the publisher.'
    }
    if ($AzureTrustedSignFile) {
        $signingMetadata = [IO.File]::ReadAllText([IO.Path]::GetFullPath($AzureTrustedSignFile)) | ConvertFrom-Json
        foreach ($field in @('Endpoint','CodeSigningAccountName','CertificateProfileName')) {
            if ([string]::IsNullOrWhiteSpace($signingMetadata.$field)) { throw "Missing Azure signing metadata field: $field" }
        }
        if (([uri]$signingMetadata.Endpoint).Scheme -ne 'https') { throw 'Azure signing requires an HTTPS endpoint' }
    }
    & (Join-Path $PSScriptRoot 'generate-branding.ps1')
    $dotnet = (Get-Command dotnet -ErrorAction Stop).Source
    & $dotnet tool restore
    if ($LASTEXITCODE -ne 0) { throw 'Could not restore the pinned Velopack CLI (.NET 8 SDK required)' }
    $hostInfo = & rustc -vV
    if ($LASTEXITCODE -ne 0) { throw 'Could not query the Rust toolchain' }
    if (-not ($hostInfo -contains 'host: x86_64-pc-windows-msvc')) {
        throw 'This release script requires the x86_64-pc-windows-msvc Rust toolchain'
    }
    if (-not $SkipBuild) {
        & $fastShotCargo build --locked --release --target-dir target\overlay
        if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    }
    $metadataText = & $fastShotCargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Could not read the dependency metadata' }
    $metadata = $metadataText | ConvertFrom-Json
    $package = $metadata.packages | Where-Object { $_.name -eq 'fastshot' -and $_.source -eq $null }
    if (@($package).Count -ne 1) { throw 'FastShot package metadata was not found' }
    $velopackSdk = @($metadata.packages | Where-Object { $_.name -eq 'velopack' })
    $velopackCli = ([IO.File]::ReadAllText((Join-Path $fastShotRoot '.config\dotnet-tools.json')) | ConvertFrom-Json).tools.vpk.version
    if ($velopackSdk.Count -ne 1 -or $velopackSdk[0].version -ne $velopackCli) {
        throw 'The Velopack Rust SDK and pinned vpk CLI versions must match'
    }
    $version = $package.version
    $destination = Join-Path $fastShotRoot "artifacts\releases\$version"
    $releaseRoot = [IO.Path]::GetFullPath((Join-Path $fastShotRoot 'artifacts\releases')) + [IO.Path]::DirectorySeparatorChar
    if (-not ([IO.Path]::GetFullPath($destination)).StartsWith($releaseRoot,[StringComparison]::OrdinalIgnoreCase)) {
        throw 'Release output must remain inside artifacts/releases'
    }
    if (Test-Path -LiteralPath $destination) { Remove-Item -LiteralPath $destination -Recurse -Force }
    [void](New-Item -ItemType Directory -Path $destination -Force)
    $payload = Join-Path $fastShotRoot ('target\packaging\' + [Guid]::NewGuid().ToString('N'))
    [void](New-Item -ItemType Directory -Path $payload -Force)
    $executable = Join-Path $payload 'FastShot.exe'
    Copy-Item -LiteralPath (Join-Path $fastShotRoot 'target\overlay\release\fastshot.exe') -Destination $executable -Force

    $readme = @"
FastShot v$version - Windows 10/11 x64
https://github.com/spl33t/FastShot

Install FastShot using FastShot-Setup.exe from the GitHub release.
FastShot starts with Windows and stays in the system tray, ready for a hotkey.
The icon may be under Windows' hidden icons. Right-click it to open Settings.
The first launch confirms installation and explains the capture shortcuts.
No administrator rights, .NET runtime or Visual C++ Redistributable is required.

Ctrl+F12: freeze the desktop and select a screenshot region.
V/P/L/A/R/H/T/N: move, pen, line, arrow, rectangle, highlighter, text, numbered steps.
Tools work across the whole screen. Only the selected crop is exported.
Text: click for automatic sizing, or drag to set the field dimensions.
Ctrl+Z / Ctrl+Y: undo / redo. Ctrl+C: copy image. Ctrl+S: save PNG.
While typing, Ctrl+C copies selected text instead of the screenshot.
Escape before selecting a region: cancel capture and return to the tray.
Escape in the editor: switch to Move; press again to close capture.

OCR runs locally through Windows.Media.Ocr and requires the appropriate
Windows OCR language component. Russian and English were tested.
The OCR button also reads QR codes locally, without Windows OCR languages.
Select a code on the screenshot or in the panel. Ctrl+C copies its contents.
HTTP/HTTPS links open only with the explicit Open link button.
OCR and QR recognition run locally. The image search button sends the selected
image with annotations to Google Lens through your browser when you use it.
Text translation uses Google Translate and requires an internet connection.

Right-click the tray icon -> Settings for a native Windows preferences window.
General: start with Windows, screenshot folder, autosave and its timing.
Hotkeys: customize capture and editor shortcuts. Ctrl+O opens OCR/QR by default.
Updates: Velopack checks GitHub releases, downloads and verifies update packages.
Automatic updates are enabled by default; disable them in Settings if preferred.
Updates download in the background, survive exit and install on the next launch.
The app verifies SHA-256 again before installing. It never restarts automatically
while you are working. Update and restart now in Settings applies it immediately
after any active capture finishes.
Three failed downloads pause automatic retries of that package; a fixed release
or manual retry is still supported. Velopack manages package replacement.
An occupied shortcut does not fail startup or roll back an update. The tray and
free shortcuts keep working; Settings shows the conflict. Missing shortcuts are
retried every five seconds without replacing another app's registration.
Uninstall through Windows Settings -> Apps -> Installed apps -> FastShot.
Uninstall removes FastShot's startup entry and keeps preferences and screenshots.
Pen and highlighter show a brush outline matching the actual stroke thickness.
Draw on screen in the tray menu starts live annotation mode (also --detach).
The Detach button switches between a frozen screenshot and the live desktop.
The canvas and tools restore their position above other normal topmost windows,
including floating video windows, without polling or stealing keyboard focus.
In live mode the first tool controls underlying windows; choose a brush to draw.
Saving captures the current desktop without the floating toolbar.
The camera button records a region as MP4 (H.264/AAC) or silent GIF.
Recording requires Windows 10 version 2004 or later; no external FFmpeg is needed.
System audio and the selected microphone can be toggled independently, even
while paused. Annotations remain editable and are included in the video.
Ctrl+C and Ctrl+S export a fresh annotated frame without closing the editor.

Current limitations:
- Screenshot and annotation state is not persisted between captures.
- PNG files contain flattened layers; editable projects are not saved.
- Mixed-DPI monitors, HDR and protected windows need further testing.

See README.md and CHANGELOG.md in the repository for detailed instructions.
See THIRD_PARTY_NOTICES.txt for dependency and bundled-font notices.
"@
    $readmePath = Join-Path $payload 'README.txt'
    Set-Content -LiteralPath $readmePath -Value $readme -Encoding UTF8

    $notices = New-Object System.Text.StringBuilder
    [void]$notices.AppendLine("FastShot v$version - third-party notices")
    [void]$notices.AppendLine('Dependency declarations and license texts supplied with the resolved packages.')
    [void]$notices.AppendLine('This file does not assign a license to FastShot itself.')
    foreach ($dependency in ($metadata.packages | Where-Object { $_.id -ne $package.id } | Sort-Object name,version)) {
        [void]$notices.AppendLine("`n================================================================")
        [void]$notices.AppendLine("$($dependency.name) $($dependency.version)")
        [void]$notices.AppendLine("License: $($dependency.license)")
        [void]$notices.AppendLine("Authors: $($dependency.authors -join ', ')")
        [void]$notices.AppendLine("Repository: $($dependency.repository)")
        $directory = Split-Path -Parent $dependency.manifest_path
        $licenseFiles = @(Get-ChildItem -LiteralPath $directory -Recurse -File | Where-Object {
            $_.Name -match '(?i)licen[cs]e|copyright|notice|^OFL\.|^UFL\.'
        } | Sort-Object FullName)
        foreach ($licenseFile in $licenseFiles) {
            $relativeName = $licenseFile.FullName.Substring($directory.Length).TrimStart([char[]]'\/')
            [void]$notices.AppendLine("`n--- $relativeName ---")
            [void]$notices.AppendLine([IO.File]::ReadAllText($licenseFile.FullName))
        }
    }
    $sysroot = & rustc --print sysroot
    foreach ($rustLicense in 'LICENSE-MIT','LICENSE-APACHE','COPYRIGHT') {
        $rustLicensePath = Join-Path $sysroot "share\doc\rust\$rustLicense"
        if (Test-Path -LiteralPath $rustLicensePath) {
            [void]$notices.AppendLine("`n--- Rust standard library: $rustLicense ---")
            [void]$notices.AppendLine([IO.File]::ReadAllText($rustLicensePath))
        }
    }
    $noticesPath = Join-Path $payload 'THIRD_PARTY_NOTICES.txt'
    Set-Content -LiteralPath $noticesPath -Value $notices.ToString() -Encoding UTF8
    $changelog = [IO.File]::ReadAllText((Join-Path $fastShotRoot 'CHANGELOG.md'))
    $section = [regex]::Match($changelog,('(?ms)^## v' + [regex]::Escape($version) + '[^\r\n]*\r?\n(.*?)(?=^## |\z)'))
    if (-not $section.Success) { throw 'The package version is missing from CHANGELOG.md' }
    $releaseNotes = Join-Path $destination 'RELEASE_NOTES.md'
    [IO.File]::WriteAllText($releaseNotes,$section.Groups[1].Value.Trim(),[Text.UTF8Encoding]::new($false))
    Copy-Item -LiteralPath $releaseNotes -Destination (Join-Path $payload 'RELEASE_NOTES.md')
    $vpkArgs = @('tool','run','vpk','--','pack','--packId','FastShot','--packVersion',$version,
        '--packDir',$payload,'--mainExe','FastShot.exe','--packTitle','FastShot','--packAuthors','spl33t',
        '--runtime','win-x64','--channel','win','--outputDir',$destination,'--noPortable','--delta','None',
        '--icon',(Join-Path $fastShotRoot 'assets\fastshot.ico'),
        '--splashImage',(Join-Path $fastShotRoot 'assets\installer-splash.png'),
        '--splashProgressColor','#7C3AED','--releaseNotes',$releaseNotes,
        '--shortcuts','StartMenuRoot','--skip-updates','--legacyConsole')
    if ($AzureTrustedSignFile) { $vpkArgs += @('--azureTrustedSignFile',[IO.Path]::GetFullPath($AzureTrustedSignFile)) }
    if ($SignParams) { $vpkArgs += @('--signParams',$SignParams) }
    if ($SignTemplate) { $vpkArgs += @('--signTemplate',$SignTemplate) }
    & $dotnet @vpkArgs
    if ($LASTEXITCODE -ne 0) { throw 'Velopack packaging failed' }
    # Keep one stable installer URL for the README and release download button.
    $setup = Get-ChildItem -LiteralPath $destination -Filter '*-Setup.exe' -File
    if (@($setup).Count -ne 1) { throw 'Expected exactly one Velopack installer' }
    if ($setup.Name -ne 'FastShot-Setup.exe') { Rename-Item -LiteralPath $setup.FullName -NewName 'FastShot-Setup.exe' }
    $inventoryPath = Join-Path $destination 'assets.win.json'
    if (Test-Path -LiteralPath $inventoryPath) {
        $inventory = [IO.File]::ReadAllText($inventoryPath).Replace(('"'+$setup.Name+'"'),'"FastShot-Setup.exe"')
        [IO.File]::WriteAllText($inventoryPath,$inventory,[Text.UTF8Encoding]::new($false))
    }
    Copy-Item -LiteralPath $noticesPath -Destination (Join-Path $destination 'THIRD_PARTY_NOTICES.txt')
    if ($RequireSigning -or $signingProviders.Count -eq 1) {
        & (Join-Path $PSScriptRoot 'verify-release-signatures.ps1') -Directory $destination
    }
    $releaseFiles = @(Get-ChildItem -LiteralPath $destination -File | Where-Object { $_.Name -ne 'RELEASE_NOTES.md' } | Sort-Object Name)
    $checksumLines = foreach ($asset in $releaseFiles) {
        $hash = (Get-FileHash -LiteralPath $asset.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $($asset.Name)"
    }
    $checksums = Join-Path $destination 'SHA256SUMS.txt'
    Set-Content -LiteralPath $checksums -Value $checksumLines -Encoding ASCII
    Get-ChildItem -LiteralPath $destination -File | Select-Object Name,Length
    Write-Output "Release files: $destination"
}
finally { Pop-Location }
