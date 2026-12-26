param([string]$Origin=$env:KATHA_ORIGIN)
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
if ($Origin -and $Origin -notmatch '^https://[a-zA-Z0-9.-]+\.ts\.net(:[0-9]+)?$'){throw 'Expected a Tailscale HTTPS origin without trailing slash'}
$env:KATHA_ORIGIN=$Origin
& .\target\release\katha.exe

