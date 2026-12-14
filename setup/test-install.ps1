<#
.SYNOPSIS
    End-to-end test of the installer, without touching a real Sweepline install.

.DESCRIPTION
    Runs dist\Sweepline-Setup-v*.exe in test mode (SWEEPLINE_SETUP_TEST), which
    installs to %TEMP%\SweeplineSetupTest, registers "Sweepline (setup test)"
    and creates "Sweepline Setup Test.lnk" shortcuts. It then checks every
    piece, uninstalls through the installed uninstall.exe (like Settings ›
    Apps does) and checks that everything is gone.
#>
$ErrorActionPreference = 'Stop'
$setup = Get-ChildItem (Join-Path $PSScriptRoot '..\dist\Sweepline-Setup-v*.exe') | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $setup) { throw 'Build the installer first: .\build-setup.ps1' }

$env:SWEEPLINE_SETUP_TEST = '1'
$dir     = Join-Path $env:TEMP 'SweeplineSetupTest'
$key     = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SweeplineSetupTest'
$start   = Join-Path ([Environment]::GetFolderPath('Programs')) 'Sweepline Setup Test.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Sweepline Setup Test.lnk'
$failed = 0
function Check($ok, $what) {
    if ($ok) { Write-Host "  PASS  $what" -ForegroundColor Green }
    else { Write-Host "  FAIL  $what" -ForegroundColor Red; $script:failed++ }
}

try {
    Write-Host "Installing with $($setup.Name) (test mode)..."
    $p = Start-Process $setup.FullName -ArgumentList '--silent', '--desktop-shortcut' -Wait -PassThru
    Check ($p.ExitCode -eq 0) 'setup exits with 0'
    Check (Test-Path (Join-Path $dir 'Sweepline.exe')) 'Sweepline.exe installed'
    Check (Test-Path (Join-Path $dir 'uninstall.exe')) 'uninstall.exe installed'
    $ver = (Get-Item (Join-Path $dir 'Sweepline.exe')).VersionInfo.ProductVersion
    Check ($ver -eq $setup.VersionInfo.ProductVersion) "installed app version $ver matches the setup"
    Check (Test-Path $start) 'Start menu shortcut created'
    Check (Test-Path $desktop) 'desktop shortcut created'
    if (Test-Path $start) {
        $lnk = (New-Object -ComObject WScript.Shell).CreateShortcut($start)
        Check ($lnk.TargetPath -eq (Join-Path $dir 'Sweepline.exe')) 'shortcut points at the installed exe'
    }
    Check (Test-Path $key) 'Installed apps entry registered'
    if (Test-Path $key) {
        $k = Get-ItemProperty $key
        Check ($k.DisplayVersion -eq $ver) "entry version $($k.DisplayVersion)"
        Check ($k.Publisher -eq 'Abiraj Vijayanathan') "entry publisher $($k.Publisher)"
        Check ($k.UninstallString -like '*uninstall.exe" --uninstall') 'entry has an uninstall command'
    }

    Write-Host 'Uninstalling through the installed uninstall.exe...'
    $p = Start-Process (Join-Path $dir 'uninstall.exe') -ArgumentList '--uninstall', '--silent' -Wait -PassThru
    Check ($p.ExitCode -eq 0) 'uninstaller exits with 0'
    Start-Sleep -Seconds 5   # the folder is removed shortly after the uninstaller exits
    Check (-not (Test-Path $dir)) 'install folder removed'
    Check (-not (Test-Path $start)) 'Start menu shortcut removed'
    Check (-not (Test-Path $desktop)) 'desktop shortcut removed'
    Check (-not (Test-Path $key)) 'Installed apps entry removed'
}
finally {
    Remove-Item Env:SWEEPLINE_SETUP_TEST -ErrorAction SilentlyContinue
    foreach ($p in @($start, $desktop)) { if (Test-Path $p) { Remove-Item $p -Force } }
    if (Test-Path $key) { Remove-Item $key -Recurse -Force }
}

if ($failed) { Write-Host "$failed check(s) failed." -ForegroundColor Red; exit 1 }
Write-Host 'All installer checks passed.' -ForegroundColor Green
