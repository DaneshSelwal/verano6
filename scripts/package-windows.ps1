# Build V6 on Windows and copy it to dist\Verano6\Verano6.exe.
# The icon and version details are embedded by crates/v6-app/build.rs.
# Needs Rust (rustup) and the Visual Studio C++ Build Tools.
#   powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
cargo build --release -p v6-app
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$out = "dist\Verano6"
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item target\release\v6.exe "$out\Verano6.exe" -Force
Copy-Item samples\*.xer $out -Force
Write-Host "Built $out\Verano6.exe"
