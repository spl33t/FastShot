param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
$fastShotRoot = Split-Path -Parent $PSScriptRoot
$fastShotCargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path -LiteralPath $fastShotCargo)) {
    $fastShotCargo = (Get-Command cargo -ErrorAction Stop).Source
}
$env:Path = (Split-Path -Parent $fastShotCargo) + ';' + $env:Path
Push-Location -LiteralPath $fastShotRoot
try {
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
    $version = $package.version
    $destination = Join-Path $fastShotRoot "artifacts\releases\$version"
    [void](New-Item -ItemType Directory -Path $destination -Force)
    $executable = Join-Path $destination 'FastShot.exe'
    Copy-Item -LiteralPath (Join-Path $fastShotRoot 'target\overlay\release\fastshot.exe') -Destination $executable -Force

    $readme = @"
FastShot v$version - Windows 10/11 x64
https://github.com/spl33t/FastShot

Run FastShot.exe. No installation or Visual C++ Redistributable is required.
The app starts in the system tray; the icon may be under Windows' hidden icons.

Ctrl+F12: freeze the desktop and select a screenshot region.
V/P/L/A/R/H/T: move, pen, line, arrow, rectangle, highlighter, text.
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
No screenshots are uploaded to a remote service.

Right-click the tray icon -> Settings for a native Windows preferences window.
General: start with Windows, screenshot folder, autosave and its timing.
Hotkeys: customize capture and editor shortcuts. Ctrl+O opens OCR/QR by default.
Updates: check GitHub releases, install manually and read the release changelog.
Automatic updates are enabled by default; disable them in Settings if preferred.
Updates download in the background, survive exit and install on the next launch.
The app verifies SHA-256 again before installing. It never restarts automatically
while you are working. Update and restart now in Settings applies it immediately
after any active capture finishes.
Damaged and abandoned update files are cleaned automatically. Three failed
downloads pause automatic retries of that file; a fixed release or manual retry
is still supported.
The previous EXE is kept until the new tray starts and stays alive for
10 seconds. An early crash restores the previous version and blocks automatic
retries of that release file. Interrupted verification is recovered next launch.
An occupied shortcut does not fail startup or roll back an update. The tray and
free shortcuts keep working; Settings shows the conflict. Missing shortcuts are
retried every five seconds without replacing another app's registration.
Keep FastShot.exe in a folder writable by your user account for in-place updates.
Pen and highlighter show a brush outline matching the actual stroke thickness.
Draw on screen in the tray menu starts live annotation mode (also --detach).
The Detach button switches between a frozen screenshot and the live desktop.
The canvas and tools restore their position above other normal topmost windows,
including floating video windows, without polling or stealing keyboard focus.
In live mode the first tool controls underlying windows; choose a brush to draw.
Saving captures the current desktop without the floating toolbar.

Current limitations:
- Screenshot and annotation state is not persisted between captures.
- PNG files contain flattened layers; editable projects are not saved.
- Mixed-DPI monitors, HDR and protected windows need further testing.

See README.md and CHANGELOG.md in the repository for detailed instructions.
See THIRD_PARTY_NOTICES.txt for dependency and bundled-font notices.
"@
    $readmePath = Join-Path $destination 'README.txt'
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
    $noticesPath = Join-Path $destination 'THIRD_PARTY_NOTICES.txt'
    Set-Content -LiteralPath $noticesPath -Value $notices.ToString() -Encoding UTF8
    $archive = Join-Path $destination "FastShot-v$version-windows-x64.zip"
    Compress-Archive -LiteralPath @($executable,$readmePath,$noticesPath) -DestinationPath $archive -Force
    $checksumLines = foreach ($asset in @($executable,$archive,$noticesPath)) {
        $hash = (Get-FileHash -LiteralPath $asset -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $([IO.Path]::GetFileName($asset))"
    }
    $checksums = Join-Path $destination 'SHA256SUMS.txt'
    Set-Content -LiteralPath $checksums -Value $checksumLines -Encoding ASCII
    Get-Item -LiteralPath @($executable,$archive,$noticesPath,$checksums) | Select-Object Name,Length
    Write-Output "Release files: $destination"
}
finally { Pop-Location }
