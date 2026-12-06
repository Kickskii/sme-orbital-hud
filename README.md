<h1 align="center">SME Orbital HUD</h1>

<p align="center">
  Dark-mode <code>640×150</code> LCD renderer and live theme studio for the <strong>3Dconnexion SpaceMouse Enterprise</strong> on Windows.
</p>

<p align="center">
  <img src="docs/screenshots/zbrush-pressed.png" width="640" alt="SpaceMouse Enterprise 640x150 LCD displaying ZBrush with Studio Pro theme and Higher Res key pressed">
</p>

<p align="center">
  Single ~10 MB Windows executable. Zero 3Dconnexion binaries bundled.<br>
  <a href="docs/THEMING.md">Theming Guide</a> &nbsp;/&nbsp; <a href="docs/ARCHITECTURE.md">Architecture</a> &nbsp;/&nbsp; <a href="LICENSE">MIT License</a>
</p>

## Why it runs alongside `3DxService.exe`

3Dconnexion's stock `3DxVirtualLCD.exe` draws white screens, triggers 16-frame zoom transitions on window changes, and binds key highlights to `InfoLine.ButtonPressed`, which lags release by 1–2 seconds.

SME Orbital HUD leaves `3DxService.exe` untouched so CAD plugins keep working. It pulls localized button labels and PNG icons from `3DxProfileServer.exe` over Windows COM, detects real-time `<Button><Pressed>true</Pressed>` states directly from `LCDCfg.xml`, and writes uncompressed `288,180`-byte 24-bpp frames to `sp3.lcdcfg.tiff` for `CWinUSBLCDMgr`.

Requires Windows 10 or 11 (x64), local [3Dconnexion 3DxWare 10](https://3dconnexion.com/us/drivers/), and a SpaceMouse Enterprise (`PID:C633`). Stopping a running stock `3DxVirtualLCD.exe` triggers one Windows UAC prompt because 3Dconnexion signs it with `uiAccess="true"`.

## Live captures across applications

Rendered at native `640×150` from local 3Dconnexion profiles on the default **Studio Pro** preset:

<p align="center">
  <img src="docs/screenshots/zbrush.png" width="49%" alt="ZBrush profile rendered in Studio Pro">
  <img src="docs/screenshots/substance-painter.png" width="49%" alt="Adobe Substance 3D Painter profile rendered in Studio Pro">
</p>
<p align="center">
  <img src="docs/screenshots/windows-explorer.png" width="49%" alt="Windows Explorer profile rendered in Studio Pro">
  <img src="docs/screenshots/zbrush-pressed.png" width="49%" alt="ZBrush profile with V3DK_2 pressed in Studio Pro">
</p>

## Built-in hardware presets

Switch presets live from the desktop workbench, the Windows tray menu, or the CLI.

**Studio Pro** (`studio`, default) — Seamless `#131417` canvas with an inset header rule, matte `#1C1D21` keycaps, minimal `R P D` axis flags, and porcelain-ivory (`#E9E7E1`) press inversion.

<img src="docs/screenshots/zbrush-pressed.png" width="640" alt="Studio Pro preset">

**Tactile Instrument** (`instrument`) — Matte carbon (`#101011`), `Consolas` title, subtle `01`–`12` key indices, center bank rule, and vermilion (`#E8522E`) active fill.

<img src="docs/screenshots/preset-instrument.png" width="640" alt="Tactile Instrument preset">

**Avionics HUD** (`avionics`) — Obsidian navy (`#090D13`), condensed `Bahnschrift` title, 45° chamfered keycaps, corner brackets, `R P D` axis flags, and aviation amber (`#E6A22E`) press fill.

<img src="docs/screenshots/preset-avionics.png" width="640" alt="Avionics HUD preset">

**Monolith OLED** (`monolith`) — Near-black `#070709` canvas using `hairline_matrix` mode: zero idle card frames, `1px` internal crosshair rules, `R P D` letter flags, and `#E8EAEF` inverted press fill.

<img src="docs/screenshots/preset-monolith.png" width="640" alt="Monolith OLED preset">

## Build and launch

```powershell
cargo test
cargo build --release --locked
.\target\release\sme-orbital-hud.exe
```

On first launch, SME Orbital HUD locates `3DxWinCore` automatically, patches `ShowAnimatedImages=False` inside stock `3DxVirtualLCD` `user.config` files, initializes `%LOCALAPPDATA%\3Dconnexion\DarkMode\state.toml`, and opens the two-pane workbench.

Click any of the 12 physical key positions directly on the `640×150` bezel preview to test pressed styling live. Close the window to keep rendering from the system tray; use **App → Quit** (or the tray menu) to exit.

<details>
<summary>CLI options, configuration paths, and stock driver restore</summary>

```text
--minimized / --tray      Start hidden in the system tray (used by Windows startup).
--show                    Focus an already running tray instance window.
--preset <id>             Apply studio, instrument, avionics, monolith, or custom and reload.
--next                    Cycle to the next built-in preset and reload.
--restore-stock           Disable startup auto-launch, restart stock 3DxVirtualLCD.exe, and exit.
```

Configuration is written atomically to `%LOCALAPPDATA%\3Dconnexion\DarkMode\state.toml`, with saved custom presets stored under `themes\*.toml`. Any existing v1 `theme.ini` is imported once automatically when `state.toml` does not exist.

</details>

## License and third-party files

Original code is under the [MIT License](LICENSE). No 3Dconnexion executables or DLLs are stored or distributed in this repository.
