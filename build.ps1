<#
.SYNOPSIS
    Builds SpaceMouseDarkMode.exe into .\dist using the built-in .NET Framework 4.x compiler.
#>
[CmdletBinding()]
param(
    [string]$OutDir = (Join-Path $PSScriptRoot 'dist'),
    [string]$CoreDir
)

$ErrorActionPreference = 'Stop'

function Resolve-3DxWinCore {
    param([string]$Hint)
    if ($Hint -and (Test-Path (Join-Path $Hint '3DxVirtualLCD.exe'))) {
        return $Hint.TrimEnd('\')
    }
    foreach ($regPath in @(
        'HKLM:\SOFTWARE\3Dconnexion\3DxWare',
        'HKLM:\SOFTWARE\WOW6432Node\3Dconnexion\3DxWare'
    )) {
        if (Test-Path $regPath) {
            $homeDir = (Get-ItemProperty -Path $regPath -ErrorAction SilentlyContinue).'Home Directory'
            if ($homeDir -and (Test-Path (Join-Path $homeDir '3DxVirtualLCD.exe'))) {
                return $homeDir.TrimEnd('\')
            }
        }
    }
    foreach ($pf in @(${env:ProgramFiles}, ${env:ProgramFiles(x86)})) {
        if ($pf) {
            $cand = Join-Path $pf '3Dconnexion\3DxWare\3DxWinCore'
            if (Test-Path (Join-Path $cand '3DxVirtualLCD.exe')) {
                return $cand
            }
        }
    }
    throw 'Could not locate 3Dconnexion 3DxWinCore (3DxVirtualLCD.exe). Ensure 3DxWare 10 is installed.'
}

$resolvedCore = Resolve-3DxWinCore -Hint $CoreDir
$runtimeDir = [System.Runtime.InteropServices.RuntimeEnvironment]::GetRuntimeDirectory()
$csc = Join-Path $runtimeDir 'csc.exe'
if (-not (Test-Path $csc)) {
    # Fallback to Framework64 v4.0.30319 if running under 32-bit PowerShell
    $csc64 = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if (Test-Path $csc64) {
        $csc = $csc64
        $runtimeDir = Split-Path $csc64 -Parent
    } else {
        throw "Could not find .NET 4.x csc.exe at $csc"
    }
}

$wpfDir = Join-Path $runtimeDir 'WPF'
$platform = if ([Environment]::Is64BitOperatingSystem) { 'x64' } else { 'anycpu' }

New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$coreRef = Join-Path $resolvedCore '3DxVirtualLCD.exe'
Copy-Item -Path (Join-Path $PSScriptRoot 'theme.ini') -Destination (Join-Path $OutDir 'theme.ini') -Force

$srcFile = Join-Path $PSScriptRoot 'src\SpaceMouseDarkMode.cs'
$exeDest = Join-Path $OutDir 'SpaceMouseDarkMode.exe'

& $csc /nologo /target:winexe /optimize+ "/platform:$platform" `
    "/r:System.dll" `
    "/r:System.Core.dll" `
    "/r:System.Drawing.dll" `
    "/r:System.Windows.Forms.dll" `
    "/r:System.Xml.dll" `
    "/r:System.Xml.Linq.dll" `
    "/r:$wpfDir\WindowsBase.dll" `
    "/r:$wpfDir\PresentationCore.dll" `
    "/r:$wpfDir\PresentationFramework.dll" `
    "/r:$coreRef" `
    "/out:$exeDest" `
    $srcFile

if ($LASTEXITCODE -ne 0) {
    throw "Compilation failed with exit code $LASTEXITCODE"
}

Write-Host "Built: $exeDest" -ForegroundColor Green
