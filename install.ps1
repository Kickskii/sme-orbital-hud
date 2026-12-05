<#
.SYNOPSIS
    Builds and installs SpaceMouseDarkMode to %LOCALAPPDATA%\3Dconnexion\DarkMode.
.PARAMETER ForceTheme
    Overwrite existing theme.ini in the install directory.
.PARAMETER InstallLogonTask
    (Requires Admin) Registers an elevated Task Scheduler logon task so stock 3DxVirtualLCD.exe
    is also stopped automatically on reboot to eliminate bright-UI flashes completely.
#>
[CmdletBinding()]
param(
    [switch]$ForceTheme,
    [switch]$InstallLogonTask,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA '3Dconnexion\DarkMode')
)

$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)

Write-Host 'Building SpaceMouseDarkMode...' -ForegroundColor Cyan
$stageDir = Join-Path $PSScriptRoot 'dist'
& (Join-Path $PSScriptRoot 'build.ps1') -OutDir $stageDir

Stop-Process -Name 'SpaceMouseDarkMode' -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 250

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
Copy-Item -Path (Join-Path $stageDir 'SpaceMouseDarkMode.exe') -Destination (Join-Path $InstallDir 'SpaceMouseDarkMode.exe') -Force
Remove-Item -Path (Join-Path $InstallDir '3DxVirtualLCD.dll') -Force -ErrorAction SilentlyContinue

$themeDest = Join-Path $InstallDir 'theme.ini'
$upgradeLegacyTheme = $false
if ((Test-Path $themeDest) -and -not $ForceTheme) {
    $existingContent = Get-Content -Path $themeDest -Raw -ErrorAction SilentlyContinue
    if ($existingContent -and ($existingContent -notmatch '(?m)^\s*Preset\s*=')) {
        Copy-Item -Path $themeDest -Destination "$themeDest.bak" -Force
        $upgradeLegacyTheme = $true
        Write-Host 'Backed up legacy theme.ini to theme.ini.bak and upgraded to Studio Pro preset.' -ForegroundColor Yellow
    }
}
if ($ForceTheme -or $upgradeLegacyTheme -or -not (Test-Path $themeDest)) {
    Copy-Item -Path (Join-Path $PSScriptRoot 'theme.ini') -Destination $themeDest -Force
}

# Disable stock 16-frame zoom/button animations in 3DxVirtualLCD user.config files if present.
$userConfigs = Get-ChildItem -Path (Join-Path $env:LOCALAPPDATA '3Dconnexion') -Recurse -Filter 'user.config' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '3DxVirtualLCD\.exe_Url_' }
foreach ($cfgFile in $userConfigs) {
    try {
        [xml]$xml = Get-Content -Path $cfgFile.FullName -Raw
        $settingsNode = $xml.SelectSingleNode('//TDx.VirtualLCD.Properties.Settings')
        if ($settingsNode) {
            foreach ($name in @('SME_ZoomOutFrames', 'SME_ZoomInFrames', 'SME_ButtonPressFrames', 'SME_ButtonReleaseFrames')) {
                $existing = $settingsNode.SelectSingleNode("setting[@name='$name']")
                if (-not $existing) {
                    $el = $xml.CreateElement('setting')
                    $el.SetAttribute('name', $name)
                    $el.SetAttribute('serializeAs', 'String')
                    $val = $xml.CreateElement('value')
                    $val.InnerText = '0'
                    $el.AppendChild($val) | Out-Null
                    $settingsNode.AppendChild($el) | Out-Null
                } else {
                    $existing.value = '0'
                }
            }
            $xml.Save($cfgFile.FullName)
            Write-Host "Disabled stock animations in $($cfgFile.FullName)" -ForegroundColor DarkGray
        }
    } catch {
        Write-Warning "Could not update $($cfgFile.FullName): $_"
    }
}

# Register Startup shortcut
$startupLnk = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Startup\SpaceMouseDarkMode.lnk'
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($startupLnk)
$shortcut.TargetPath = Join-Path $InstallDir 'SpaceMouseDarkMode.exe'
$shortcut.WorkingDirectory = $InstallDir
$shortcut.Description = 'Custom Dark Mode HUD for 3Dconnexion SpaceMouse Enterprise LCD'
$shortcut.Save()

# Stop stock 3DxVirtualLCD if running with sufficient privileges so only the custom HUD writes sp3.lcdcfg.tiff
$stockProc = Get-Process -Name '3DxVirtualLCD' -ErrorAction SilentlyContinue
if ($stockProc) {
    if ($isAdmin) {
        Stop-Process -Name '3DxVirtualLCD' -Force -ErrorAction SilentlyContinue
        Write-Host 'Stopped stock 3DxVirtualLCD.exe for zero-flash rendering.' -ForegroundColor Green
    } else {
        Write-Warning '3DxVirtualLCD.exe is currently running with UIAccess privileges. Run install.ps1 as Administrator (or close 3DxVirtualLCD.exe in Task Manager) to eliminate bright-UI flashes.'
    }
}

if ($InstallLogonTask) {
    if (-not $isAdmin) {
        throw '-InstallLogonTask requires an Administrator PowerShell session.'
    }
    $userId = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    $taskCmd = "Start-Sleep -Seconds 6; Stop-Process -Name 3DxVirtualLCD -Force -ErrorAction SilentlyContinue; Start-Process -FilePath '$InstallDir\SpaceMouseDarkMode.exe' -WorkingDirectory '$InstallDir'"
    $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -WindowStyle Hidden -Command `"$taskCmd`""
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $userId
    $principal = New-ScheduledTaskPrincipal -UserId $userId -LogonType Interactive -RunLevel Highest
    Register-ScheduledTask -TaskName 'SpaceMouseDarkMode' -Action $action -Trigger $trigger -Principal $principal -Force | Out-Null
    Write-Host 'Registered elevated logon task: SpaceMouseDarkMode' -ForegroundColor Green
}

# Launch SpaceMouseDarkMode.exe on the interactive desktop session
if ($isAdmin) {
    $userId = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    $tmpName = 'SpaceMouseDarkModeLaunchOnce'
    $act = New-ScheduledTaskAction -Execute (Join-Path $InstallDir 'SpaceMouseDarkMode.exe') -WorkingDirectory $InstallDir
    $prin = New-ScheduledTaskPrincipal -UserId $userId -LogonType Interactive -RunLevel Limited
    Register-ScheduledTask -TaskName $tmpName -Action $act -Principal $prin -Force | Out-Null
    Start-ScheduledTask -TaskName $tmpName
    Start-Sleep -Seconds 2
    Unregister-ScheduledTask -TaskName $tmpName -Confirm:$false -ErrorAction SilentlyContinue
} else {
    Start-Process -FilePath (Join-Path $InstallDir 'SpaceMouseDarkMode.exe') -WorkingDirectory $InstallDir
    Start-Sleep -Seconds 1
}

$running = Get-Process -Name 'SpaceMouseDarkMode' -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "SpaceMouseDarkMode is running (PID $($running.Id -join ', '))." -ForegroundColor Green
    Write-Host "Customize colors anytime in: $themeDest" -ForegroundColor Cyan
} else {
    Write-Warning 'SpaceMouseDarkMode.exe did not stay running; check hud.log in the install directory.'
}
