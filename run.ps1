param([switch]$Demo)

$ErrorActionPreference = 'Stop'
$screenTextCargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path -LiteralPath $screenTextCargo)) {
    $screenTextCargo = (Get-Command cargo -ErrorAction Stop).Source
}
$screenTextCargoDirectory = Split-Path -Parent $screenTextCargo
$env:Path = $screenTextCargoDirectory + ';' + $env:Path
Push-Location -LiteralPath $PSScriptRoot
try {
    if ($Demo) { & $screenTextCargo run --release --target-dir target\overlay -- --demo }
    else { & $screenTextCargo run --release --target-dir target\overlay }
    if ($LASTEXITCODE -ne 0) { throw "FastShot exited with code $LASTEXITCODE" }
}
finally { Pop-Location }
