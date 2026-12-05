# SME Orbital HUD (`sme-orbital-hud`)

A lightweight, custom `640×150` dark-mode LCD HUD for the **3Dconnexion SpaceMouse Enterprise** on Windows.

Instead of replacing 3Dconnexion's core `3DxService.exe` driver (which Windows CAD/3D apps rely on), this runs alongside `3DxService.exe`, reads active app profiles and icons via 3Dconnexion's own `TDx.FocusAppProfile` + `LCDCfg.xml`, and renders a clean, high-contrast dark UI directly into `sp3.lcdcfg.tiff` (`CWinUSBLCDMgr` pushes it to the hardware display).

## Screenshots

| Profile | Preview |
| :--- | :--- |
| **ZBrush** | ![ZBrush Dark HUD](docs/screenshots/zbrush.png) |
| **ZBrush (Key Pressed)** | ![ZBrush Key Pressed](docs/screenshots/zbrush-pressed.png) |
| **Adobe Substance 3D Painter** | ![Substance 3D Painter Dark HUD](docs/screenshots/substance-painter.png) |
| **Windows Explorer** | ![Windows Explorer Dark HUD](docs/screenshots/windows-explorer.png) |

## Features
- **Deep OLED-style dark layout:** Rounded gradient key cards (`#1B2331 → #141A24`) on `#0B0E14`, cleanly split into left (`V3DK_1..3, 7..9`) and right (`V3DK_4..6, 10..12`) banks.
- **Smart dark-mode icon recoloring:** Automatically lifts dark/black monochrome outlines (`Copy`, `Cut`, `Paste`, `Undo`, `Redo`, `Select All`, etc.) to crisp light tones while preserving colored accents (3Dconnexion cyan highlights and full-color app logos).
- **Live header & filter pills:** Displays the active application icon/title alongside live `ROT`, `PAN`, and `DOM` status pills.
- **Instant key-press feedback:** Reads real-time `<Pressed>` states (`<Button><Pressed>true</Pressed>`) rather than `InfoLine.ButtonPressed` (which `3DxService.exe` keeps alive for ~1–2s), caches the unpressed `640×150` base bitmap + recolored icons per app, and safely retries writes when `CWinUSBLCDMgr` locks `sp3.lcdcfg.tiff` mid-USB-transfer.
- **Zero-dependency build:** Compiles on any Windows 10/11 machine with **3DxWare 10** installed using the built-in .NET Framework 4.x `csc.exe` compiler.

## Requirements
- Windows 10 or Windows 11 (x64)
- [3Dconnexion 3DxWare 10](https://3dconnexion.com/us/drivers/) installed (`3DxWinCore`)
- 3Dconnexion SpaceMouse Enterprise

## Quick Install
Open PowerShell (run **as Administrator** if you also want stock `3DxVirtualLCD.exe` stopped automatically so there is zero bright-UI flash):

```powershell
Set-ExecutionPolicy -Scope Process Bypass
.\install.ps1
```

To also register an elevated logon task that stops stock `3DxVirtualLCD.exe` 6 seconds after login on future reboots:

```powershell
.\install.ps1 -InstallLogonTask
```

> **Note:** Stopping `3DxVirtualLCD.exe` only stops the stock bright LCD renderer and optional on-monitor OSD popup. Your SpaceMouse axes, buttons, radial menus (`3dxpiemenus`), app profiles (`3DxProfileServer`), and hardware LCD (`3DxService.exe` + `SpaceMouseDarkMode.exe`) continue working normally.

## Customizing Colors
Edit `%LOCALAPPDATA%\3Dconnexion\DarkMode\theme.ini` (any `#AARRGGBB` or `#RRGGBB` hex color) and save — the SpaceMouse display updates automatically without restarting:

```ini
CanvasColor=#ff0b0e14
HeaderColor=#ff10151f
CardTopColor=#ff1b2331
CardBottomColor=#ff141a24
CardPressedTopColor=#ff155e8f
CardPressedBottomColor=#ff0d3e61
CardPressedBorderColor=#ff38bdf8
TextColor=#ffdbe4f0
IconLightColor=#ffe6edf6
```

## Build Only
To compile into `.\dist` without installing:

```powershell
.\build.ps1
```

## Uninstall
```powershell
.\uninstall.ps1 -RemoveFiles -RestartStockLcd
```

## License & Third-Party Software
* All original source code in this repository is licensed under the [MIT License](LICENSE).
* **No 3Dconnexion binaries are included or redistributed** in this repository (`dist/`, `*.exe`, and `*.dll` are excluded via `.gitignore`). At build and runtime, SME Orbital HUD (`SpaceMouseDarkMode`) references your locally installed 3Dconnexion 3DxWare 10 assemblies (`3DxVirtualLCD.exe`) directly from `3DxWinCore`.

