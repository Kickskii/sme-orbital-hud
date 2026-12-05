# SME Orbital HUD (`sme-orbital-hud`)

A lightweight, custom `640×150` dark-mode LCD HUD for the **3Dconnexion SpaceMouse Enterprise** on Windows, featuring **four switchable hardware UI presets** (with **Studio Pro** as default) and a **System Tray switcher**.

Instead of replacing 3Dconnexion's core `3DxService.exe` driver (which Windows CAD/3D apps rely on), this runs alongside `3DxService.exe`, reads active app profiles and icons via 3Dconnexion's own `TDx.FocusAppProfile` + `LCDCfg.xml`, and renders directly into `sp3.lcdcfg.tiff` (`CWinUSBLCDMgr` pushes it to the hardware display).

## Screenshots (Studio Pro Default)

| Profile | Preview |
| :--- | :--- |
| **ZBrush** | ![ZBrush Studio Pro](docs/screenshots/zbrush.png) |
| **ZBrush (Key Pressed)** | ![ZBrush Studio Pro Pressed](docs/screenshots/zbrush-pressed.png) |
| **Adobe Substance 3D Painter** | ![Substance 3D Painter Studio Pro](docs/screenshots/substance-painter.png) |
| **Windows Explorer** | ![Windows Explorer Studio Pro](docs/screenshots/windows-explorer.png) |

## Included Hardware UI Presets

| Preset | ZBrush Preview | Style |
| :--- | :--- | :--- |
| **Studio Pro** *(default)* | ![Studio Pro](docs/screenshots/zbrush-pressed.png) | Matte charcoal (`#161619`), flat `1px`-bordered keycaps, steel-blue `#3E6CA8` active highlight, compact `ROT`/`PAN`/`DOM` tags. |
| **Tactile Instrument** | ![Tactile Instrument](docs/screenshots/preset-instrument.png) | Matte carbon (`#0A0A0C`), `Consolas` uppercase title, `01`–`12` key numbering, micro-LED dots, vermilion `#FF4D2E` inversion. |
| **Avionics HUD** | ![Avionics HUD](docs/screenshots/preset-avionics.png) | Instrument black (`#05070A`), `Bahnschrift` title + `PID:C633` tag, 45° chamfered keycaps & bank brackets, amber `#F5A623` active state. |
| **Monolith OLED** | ![Monolith OLED](docs/screenshots/preset-monolith.png) | Pure `#000000` canvas, borderless `#111216` pads, typographic `R P D` flags, crisp `#F5F5F7` white press inversion. |

## Switching Presets

- **System Tray Switcher:** Left-click or right-click the **SME Orbital HUD** icon in your Windows taskbar notification area to switch between `Studio Pro`, `Tactile Instrument`, `Avionics HUD`, and `Monolith OLED`, cycle presets, or open `theme.ini`. The SpaceMouse LCD updates live in milliseconds.
- **CLI / Macro Switching:** Bind a SpaceMouse button or shortcut to switch presets on the running daemon:
  ```powershell
  .\SpaceMouseDarkMode.exe --preset instrument
  .\SpaceMouseDarkMode.exe --next
  ```
- **Config File:** Edit `Preset=` (`studio | instrument | avionics | monolith`) or uncomment hex color overrides in `%LOCALAPPDATA%\3Dconnexion\DarkMode\theme.ini`.

## Features
- **Purpose-built `640×150` hardware presets:** Flat matte, chamfered, and borderless UIs designed to sit cleanly beneath CAD/DCC viewports.
- **Smart dark-mode icon recoloring:** Automatically lifts dark monochrome outlines (`Copy`, `Cut`, `Paste`, `Undo`, `Redo`, `Select All`, etc.) while preserving colored highlights and full-color app icons.
- **Instant key-press feedback:** Reads real-time `<Pressed>` states (`<Button><Pressed>true</Pressed>`) rather than `InfoLine.ButtonPressed` (which `3DxService.exe` keeps alive for ~1–2s), caches the unpressed `640×150` base bitmap + recolored icons per app & preset, and retries writes cleanly if `CWinUSBLCDMgr` is mid-transfer.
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
