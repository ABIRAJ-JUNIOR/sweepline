<#
.SYNOPSIS
    Builds dist\Sweepline-Setup-v<version>.exe, the click-to-install installer.

.DESCRIPTION
    1. Builds the app (target\release\sweepline.exe).
    2. Builds the setup crate with that exe embedded as its payload.
    3. Copies the result to dist\.
    Respects CARGO_TARGET_DIR if you set it (useful when the project path is long).
#>
# Not 'Stop': Windows PowerShell 5.1 treats cargo's progress output on stderr
# as errors. Failures are detected from cargo's exit code instead.
$ErrorActionPreference = 'Continue'
Set-Location $PSScriptRoot

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }

cargo build --release -p sweepline
if ($LASTEXITCODE) { throw 'Building Sweepline failed.' }

$env:SWEEPLINE_PAYLOAD = Join-Path $target 'release\sweepline.exe'
cargo build --release -p sweepline-setup
$code = $LASTEXITCODE
Remove-Item Env:SWEEPLINE_PAYLOAD
if ($code) { throw 'Building the installer failed.' }

$version = (Get-Item (Join-Path $target 'release\sweepline.exe')).VersionInfo.ProductVersion
New-Item -ItemType Directory -Force dist -ErrorAction Stop | Out-Null
$out = Join-Path $PSScriptRoot "dist\Sweepline-Setup-v$version.exe"
Copy-Item (Join-Path $target 'release\sweepline-setup.exe') $out -Force -ErrorAction Stop
Write-Host "Built $out" -ForegroundColor Green
