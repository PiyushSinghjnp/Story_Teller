$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$env:Path="$HOME\.cargo\bin;$env:Path"
$env:KATHA_DATA=Join-Path $env:LOCALAPPDATA 'Katha-dev'
Push-Location web
try {
 npm.cmd run build
 if ($LASTEXITCODE) {throw 'Frontend build failed'}
} finally {Pop-Location}
cargo run --locked

