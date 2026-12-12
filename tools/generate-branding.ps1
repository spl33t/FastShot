$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$taskAssets = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets'
$taskBranding = Join-Path $taskAssets 'app-branding'
function Write-BrandingFile([string]$Path,[byte[]]$Bytes) {
    if ((Test-Path -LiteralPath $Path) -and [Convert]::ToBase64String([IO.File]::ReadAllBytes($Path)) -eq [Convert]::ToBase64String($Bytes)) { return }
    [IO.File]::WriteAllBytes($Path,$Bytes)
}
# Wrap the supplied PNG sizes in an ICO without resampling or redrawing the artwork.
$taskSizes = @(16,32,48,64,128,256)
$taskImages = @($taskSizes | ForEach-Object { ,([IO.File]::ReadAllBytes((Join-Path $taskBranding "sizes\app-icon\$_.png"))) })
$taskIconStream = New-Object IO.MemoryStream
$taskIconWriter = New-Object IO.BinaryWriter($taskIconStream)
try {
    $taskIconWriter.Write([uint16]0); $taskIconWriter.Write([uint16]1); $taskIconWriter.Write([uint16]$taskSizes.Count)
    $taskOffset = 6 + 16 * $taskSizes.Count
    for ($taskIndex = 0; $taskIndex -lt $taskSizes.Count; $taskIndex++) {
        $taskSizeByte = if ($taskSizes[$taskIndex] -eq 256) { [byte]0 } else { [byte]$taskSizes[$taskIndex] }
        $taskIconWriter.Write($taskSizeByte); $taskIconWriter.Write($taskSizeByte)
        $taskIconWriter.Write([byte]0); $taskIconWriter.Write([byte]0)
        $taskIconWriter.Write([uint16]1); $taskIconWriter.Write([uint16]32)
        $taskIconWriter.Write([uint32]$taskImages[$taskIndex].Length); $taskIconWriter.Write([uint32]$taskOffset)
        $taskOffset += $taskImages[$taskIndex].Length
    }
    foreach ($taskImage in $taskImages) { $taskIconWriter.Write([byte[]]$taskImage) }
    $taskIconWriter.Flush()
    Write-BrandingFile (Join-Path $taskAssets 'fastshot.ico') $taskIconStream.ToArray()
} finally { $taskIconWriter.Dispose(); $taskIconStream.Dispose() }

# Render the installer layout with the supplied logo for a light background.
$taskLogo = [Drawing.Image]::FromFile((Join-Path $taskBranding 'logo-light.png'))
$taskSplash = New-Object Drawing.Bitmap(600,260)
$taskGraphics = [Drawing.Graphics]::FromImage($taskSplash)
$taskHeadingFont = New-Object Drawing.Font('Segoe UI',15,[Drawing.FontStyle]::Regular)
$taskTextFont = New-Object Drawing.Font('Segoe UI',12)
$taskSplashStream = New-Object IO.MemoryStream
try {
    $taskGraphics.Clear([Drawing.Color]::White)
    $taskGraphics.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $taskGraphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $taskGraphics.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $taskLogoWidth = 350
    $taskLogoHeight = [int][math]::Round($taskLogo.Height * $taskLogoWidth / $taskLogo.Width)
    $taskGraphics.DrawImage($taskLogo,40,40,$taskLogoWidth,$taskLogoHeight)
    $taskGraphics.DrawString('Устанавливаем FastShot…',$taskHeadingFont,[Drawing.Brushes]::Black,40,142)
    $taskGraphics.DrawString('Скриншоты по горячей клавише. Всегда под рукой.',$taskTextFont,[Drawing.Brushes]::DimGray,40,188)
    $taskSplash.Save($taskSplashStream,[Drawing.Imaging.ImageFormat]::Png)
    Write-BrandingFile (Join-Path $taskAssets 'installer-splash.png') $taskSplashStream.ToArray()
} finally {
    $taskSplashStream.Dispose(); $taskHeadingFont.Dispose(); $taskTextFont.Dispose()
    $taskGraphics.Dispose(); $taskSplash.Dispose(); $taskLogo.Dispose()
}
