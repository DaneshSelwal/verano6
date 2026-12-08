# Build V6 on Windows and copy it to dist\Verano6\Verano6.exe.
# The icon and version details are embedded by crates/v6-app/build.rs.
# Needs Rust (rustup) and the Visual Studio C++ Build Tools.
#   powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1 [-Zip]
param([switch]$Zip)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
cargo build --release --locked -p v6-app
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$out = "dist\Verano6"
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item target\release\v6.exe "$out\Verano6.exe" -Force
Copy-Item samples\*.xer $out -Force
Copy-Item README.md $out -Force
Write-Host "Built $out\Verano6.exe"
if ($Zip) {
  $zipPath = "dist\Verano-6-Windows-x64.zip"
  if (Test-Path $zipPath) { Remove-Item $zipPath }
  Compress-Archive -Path $out -DestinationPath $zipPath
  Write-Host "Built $zipPath"
}
