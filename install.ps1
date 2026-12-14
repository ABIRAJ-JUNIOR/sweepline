<#
.SYNOPSIS
    Installs Sweepline for the current user (no admin needed), or removes it.

.DESCRIPTION
    - Copies Sweepline.exe to %LOCALAPPDATA%\Programs\Sweepline
    - Adds a Start menu shortcut, so Windows search finds "Sweepline"
    - Registers it under Settings > Apps > Installed apps, with Uninstall
    By default the exe is downloaded from the latest GitHub release.

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Source .\sweepline.exe
.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Uninstall
#>
param(
    # Install this local exe instead of downloading the latest release.
    [string]$Source,
    # Also put a shortcut on the desktop.
    [switch]$DesktopShortcut,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'
$Repo       = 'ABIRAJ-JUNIOR/sweepline'
$InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\Sweepline'
$Exe        = Join-Path $InstallDir 'Sweepline.exe'
$StartLnk   = Join-Path ([Environment]::GetFolderPath('Programs')) 'Sweepline.lnk'
$DesktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Sweepline.lnk'
$UninstKey  = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Sweepline'

function Stop-Installed {
    Get-Process -Name sweepline -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $Exe } |
        ForEach-Object { $_.CloseMainWindow() | Out-Null; if (-not $_.WaitForExit(3000)) { $_.Kill() } }
}

if ($Uninstall) {
    Stop-Installed
    foreach ($p in @($StartLnk, $DesktopLnk)) { if (Test-Path $p) { Remove-Item $p -Force } }
    if (Test-Path $UninstKey) { Remove-Item $UninstKey -Recurse -Force }
    if (Test-Path $InstallDir) {
        # This script may be running from inside the folder: remove it once we exit.
        Start-Process -WindowStyle Hidden cmd.exe -ArgumentList "/c ping 127.0.0.1 -n 3 >nul & rmdir /s /q `"$InstallDir`""
    }
    Write-Host 'Sweepline has been uninstalled.' -ForegroundColor Green
    return
}

New-Item -ItemType Directory -Force $InstallDir | Out-Null
Stop-Installed

if ($Source) {
    $src = (Resolve-Path $Source).Path
    Copy-Item $src $Exe -Force
    Write-Host "Installed from $src"
} else {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $release = Invoke-RestMethod "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ 'User-Agent' = 'sweepline-installer' }
    $asset = $release.assets | Where-Object { $_.name -like '*windows-x64.exe' } | Select-Object -First 1
    if (-not $asset) { throw "No Windows exe found in release $($release.tag_name)." }
    Write-Host "Downloading $($asset.name) ($($release.tag_name))..."
    Invoke-WebRequest $asset.browser_download_url -OutFile $Exe -UseBasicParsing
}

# Keep a copy of this script next to the exe for Uninstall.
Copy-Item $PSCommandPath (Join-Path $InstallDir 'install.ps1') -Force -ErrorAction SilentlyContinue

$shell = New-Object -ComObject WScript.Shell
$links = @($StartLnk)
if ($DesktopShortcut) { $links += $DesktopLnk }
foreach ($path in $links) {
    $lnk = $shell.CreateShortcut($path)
    $lnk.TargetPath       = $Exe
    $lnk.WorkingDirectory = $InstallDir
    $lnk.IconLocation     = "$Exe,0"
    $lnk.Description      = 'Find and remove temp, cache and junk files'
    $lnk.Save()
}

$version = (Get-Item $Exe).VersionInfo.ProductVersion
$uninstallCmd = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\install.ps1`" -Uninstall"
New-Item -Path $UninstKey -Force | Out-Null
$props = @{
    DisplayName     = 'Sweepline'
    DisplayVersion  = "$version"
    Publisher       = 'Abiraj Vijayanathan'
    DisplayIcon     = "$Exe,0"
    InstallLocation = $InstallDir
    UninstallString = $uninstallCmd
    URLInfoAbout    = "https://github.com/$Repo"
}
foreach ($k in $props.Keys) { Set-ItemProperty -Path $UninstKey -Name $k -Value $props[$k] }
Set-ItemProperty -Path $UninstKey -Name NoModify -Value 1 -Type DWord
Set-ItemProperty -Path $UninstKey -Name NoRepair -Value 1 -Type DWord
Set-ItemProperty -Path $UninstKey -Name EstimatedSize -Value ([int]((Get-Item $Exe).Length / 1KB)) -Type DWord

Write-Host "Sweepline $version is installed. Search for 'Sweepline' in the Start menu." -ForegroundColor Green
