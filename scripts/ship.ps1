# Builds Kontho, installs it and starts it. No clicks.   powershell -ExecutionPolicy Bypass -File scripts\ship.ps1
#   -SkipBuild   install what was built last
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Get-Content "$root\src-tauri\tauri.conf.json" -Raw | ConvertFrom-Json).version
if (-not $SkipBuild) {
  if (-not (Test-Path "$root\src-tauri\speech\bn.tzf")) { & "$PSScriptRoot\get-speech.ps1" }
  Push-Location $root
  try { npx --yes '@tauri-apps/cli@2' build; if ($LASTEXITCODE) { throw 'The build failed.' } } finally { Pop-Location }
}
$setup = "$root\src-tauri\target\release\bundle\nsis\Kontho_${version}_x64-setup.exe"
if (-not (Test-Path $setup)) { throw "Not built yet: $setup" }
$dir = "$env:LOCALAPPDATA\Kontho"
# Only the installed Kontho is stopped, not a copy that is being developed.
Get-Process kontho -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" } | Stop-Process -Force
Start-Sleep -Milliseconds 600
$p = Start-Process $setup '/S' -PassThru -Wait
if ($p.ExitCode) { throw "Setup ended with code $($p.ExitCode)." }
$exe = "$dir\kontho.exe"
$got = (Get-Item $exe).VersionInfo.ProductVersion
if ($got -ne $version) { throw "Expected $version but $got is installed." }
# Through Explorer, so that Kontho runs as a normal program of its own and not as part of this window.
Start-Process explorer.exe $exe
for ($i = 0; $i -lt 40; $i++) { Start-Sleep -Milliseconds 250; $r = Get-Process kontho -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }; if ($r) { "Kontho $version is installed and running (process $($r[0].Id))."; exit 0 } }
throw 'Kontho was installed but did not start.'
