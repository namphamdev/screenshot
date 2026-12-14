# Builds snapr.exe for Windows x64 and zips it with the license and readme.
# Usage: pwsh scripts/package-windows.ps1
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$meta = cargo metadata --no-deps --format-version 1 | ConvertFrom-Json
$version = ($meta.packages | Where-Object { $_.name -eq "snapr" }).version

cargo build --release --locked -p snapr
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$out = "dist/windows"
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force -Path "$out/Snapr" | Out-Null
Copy-Item "target/release/snapr.exe" "$out/Snapr/Snapr.exe"
Copy-Item "LICENSE" "$out/Snapr/LICENSE.txt"
Copy-Item "README.md" "$out/Snapr/README.md"

$zip = "dist/Snapr-$version-windows-x64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$out/Snapr" -DestinationPath $zip
Write-Output $zip
