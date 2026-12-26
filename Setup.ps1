$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$env:Path="$HOME\.cargo\bin;$env:Path"
if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {throw "Install stable Rust first. See README."}
if (!(Get-Command npm.cmd -ErrorAction SilentlyContinue)) {throw "Install Node 22.12+ first."}
Push-Location web
try {
 npm.cmd ci
 if ($LASTEXITCODE) {throw 'npm ci failed'}
 npm.cmd run build
 if ($LASTEXITCODE) {throw 'UI build failed'}
} finally {Pop-Location}
cargo build --locked --release
if ($LASTEXITCODE) {throw 'Rust build failed'}
Write-Host 'Ready. Run .\Start.ps1'

