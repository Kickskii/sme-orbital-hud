# SME Orbital HUD (`sme-orbital-hud`)

A single self-contained Rust desktop application & live `640×150` dark-mode LCD HUD for the **3Dconnexion SpaceMouse Enterprise** on Windows.

Instead of replacing 3Dconnexion's core `3DxService.exe` driver (which Windows CAD/3D apps rely on), SME Orbital HUD runs alongside `3DxService.exe`, reads real-time button/filter state from `LCDCfg.xml` plus localized labels and PNG icon streams directly from `3DxProfileServer.exe` over native Windows COM, and pushes crisp `640×150` frames to `sp3.lcdcfg.tiff` (`CWinUSBLCDMgr` updates the hardware display).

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

## Features

- **Single self-contained executable:** Compiles with `cargo build --release` into one standalone `target/release/sme-orbital-hud.exe` with no installer scripts, no `.NET` dependency, and no redistributed 3Dconnexion binaries.
- **Automatic first-run setup:** On first launch, initializes `%LOCALAPPDATA%\3Dconnexion\DarkMode\state.toml`, disables 16-frame zoom/press animations in `3DxVirtualLCD` `user.config` files, detects `3DxWare\3DxWinCore` automatically via the Windows Registry (`HKLM\SOFTWARE\3Dconnexion\3DxWare` / `WOW6432Node`) or `Program Files`, and offers one-click UAC elevation if `3DxVirtualLCD.exe` is running with `UIAccess` privileges.
- **Live Desktop Theme Editor & Preview (`eframe`/`egui` + System Tray):**
  - Real-time `640×150` hardware preview inside the window (with a **Simulate Key Press (`V3DK_2`)** toggle for editing pressed-key colors).
  - Switch between `Studio Pro`, `Tactile Instrument`, `Avionics HUD`, `Monolith OLED`, or custom saved `.toml` themes from either the window or the system tray icon.
  - Full visual color & layout editor (`card_radius`, 45° chamfers, borderless pads, key numbers, filter indicator styles, header font) with instant hardware updates and persistent `state.toml` storage.
  - **Restore** dropdown menu to reset the active preset, reset all customizations back to `Studio Pro`, or restore stock `3DxVirtualLCD.exe` and revert Windows startup integration.
- **Instant key-press feedback:** Reads real-time `<Button><Pressed>true</Pressed>` elements from `LCDCfg.xml` rather than `InfoLine.ButtonPressed` (which `3DxService.exe` holds for ~1–2s), with pure-Rust `tiny-skia` + `cosmic-text` rendering and uncompressed 24-bpp Baseline TIFF encoding.

## Requirements

- Windows 10 or Windows 11 (x64)
- [3Dconnexion 3DxWare 10](https://3dconnexion.com/us/drivers/) installed (`3DxWinCore`)
- 3Dconnexion SpaceMouse Enterprise

## Build & Run

```powershell
cargo build --release
```

Run the standalone binary directly:

```powershell
.\target\release\sme-orbital-hud.exe
```

### CLI Options

| Flag | Description |
| :--- | :--- |
| `--minimized` / `--tray` | Start hidden in the Windows system tray (used automatically by the optional Windows startup entry). |
| `--show` | Bring an already-running tray instance to the foreground. |
| `--preset <studio\|instrument\|avionics\|monolith>` | Switch presets cleanly on the running instance or before launch. |
| `--next` | Cycle to the next built-in preset. |
| `--restore-stock` | Disable custom startup, relaunch stock `<3DxWinCore>\3DxVirtualLCD.exe`, and exit. |

## Custom Themes

See [docs/THEMING.md](docs/THEMING.md) for the complete `state.toml` and `themes/*.toml` schema, all color/layout keys, legacy `theme.ini` migration notes, and examples for importing/exporting shareable custom themes.

## License & Third-Party Software

- All original source code in this repository is licensed under the [MIT License](LICENSE).
- **No 3Dconnexion binaries or proprietary assets are included or redistributed** in this repository (`target/`, `*.exe`, and `*.dll` are excluded via `.gitignore`). At runtime, SME Orbital HUD locates your local `3DxWare` installation dynamically and communicates with `3DxService.exe` and `3DxProfileServer.exe` via Windows COM and local `%LOCALAPPDATA%\3Dconnexion` files.
