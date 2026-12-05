<#
.SYNOPSIS
    Stops and removes SpaceMouseDarkMode and optionally restores stock 3DxVirtualLCD.
#>
[CmdletBinding()]
param(
    [switch]$RemoveFiles,
    [switch]$RestartStockLcd,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA '3Dconnexion\DarkMode')
)

$ErrorActionPreference = 'Stop'

Stop-Process -Name 'SpaceMouseDarkMode' -Force -ErrorAction SilentlyContinue

$startupLnk = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Startup\SpaceMouseDarkMode.lnk'
if (Test-Path $startupLnk) {
    Remove-Item -Path $startupLnk -Force
    Write-Host "Removed Startup shortcut: $startupLnk"
}

if (Get-ScheduledTask -TaskName 'SpaceMouseDarkMode' -ErrorAction SilentlyContinue) {
    Unregister-ScheduledTask -TaskName 'SpaceMouseDarkMode' -Confirm:$false -ErrorAction SilentlyContinue
    Write-Host 'Removed Scheduled Task: SpaceMouseDarkMode'
}

if ($RemoveFiles -and (Test-Path $InstallDir)) {
    Remove-Item -Path $InstallDir -Recurse -Force
    Write-Host "Removed directory: $InstallDir"
}

if ($RestartStockLcd) {
    $core = Join-Path $env:ProgramFiles '3Dconnexion\3DxWare\3DxWinCore'
    $vlcd = Join-Path $core '3DxVirtualLCD.exe'
    if (Test-Path $vlcd) {
        Start-Process -FilePath $vlcd -WorkingDirectory $core
        Write-Host 'Started stock 3DxVirtualLCD.exe'
    }
}

Write-Host 'Uninstall complete.' -ForegroundColor Green
