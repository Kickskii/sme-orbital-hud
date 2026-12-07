<h1 align="center">SME Orbital HUD</h1>

<p align="center">
  Dark-mode <code>640×150</code> LCD renderer and live theme studio for the <strong>3Dconnexion SpaceMouse Enterprise</strong> on Windows.
</p>

<p align="center">
  <img src="docs/screenshots/zbrush-pressed.png" width="640" alt="SpaceMouse Enterprise 640x150 LCD displaying ZBrush with Studio Pro theme and Higher Res key pressed">
</p>

<p align="center">
  Single ~10 MB Windows executable. Zero 3Dconnexion binaries bundled.<br>
  <a href="docs/THEMING.md">Theming Guide</a> &nbsp;/&nbsp; <a href="docs/ARCHITECTURE.md">Architecture</a> &nbsp;/&nbsp; <a href="AGENTS.md">Agent Handoff</a> &nbsp;/&nbsp; <a href="CONTRIBUTING.md">Contributing</a> &nbsp;/&nbsp; <a href="LICENSE">MIT License</a>
</p>

## Why it runs alongside `3DxService.exe`

3Dconnexion's stock `3DxVirtualLCD.exe` draws white screens, triggers 16-frame zoom transitions on window changes, and binds key highlights to `InfoLine.ButtonPressed`, which lags release by 1–2 seconds.

SME Orbital HUD leaves `3DxService.exe` untouched so CAD plugins keep working. It pulls localized button labels and PNG icons from `3DxProfileServer.exe` over Windows COM, detects real-time `<Button><Pressed>true</Pressed>` states directly from `LCDCfg.xml`, and writes uncompressed `288,180`-byte 24-bpp frames to `sp3.lcdcfg.tiff` for `HIDDev.dll` (`CWinUSBLCDMgr`), which compresses USB Bulk OUT packets on the driver side.

The background tray process (`--minimized`) uses a pure-Win32 message loop (`~17–18 MB` working set, `~5 MB` private, zero OpenGL/VRAM). The `eframe`/`glow` theme editor runs on demand (`--editor` / `--show`) and unloads its GPU resources completely when closed.

Requires Windows 10 or 11 (x64), local [3Dconnexion 3DxWare 10](https://3dconnexion.com/us/drivers/), and a SpaceMouse Enterprise (`PID:C633`). Stopping a running stock `3DxVirtualLCD.exe` triggers a Windows UAC prompt because 3Dconnexion signs it with `uiAccess="true"`.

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

## Themes

Switch themes live from the desktop workbench, the Windows tray menu, or `--preset`.

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>Studio Pro</strong> (<code>studio</code>, default)<br>
      Seamless <code>#131417</code> canvas, matte <code>#1C1D21</code> keycaps, <code>R P D</code> axis flags, porcelain <code>#E9E7E1</code> press inversion.<br><br>
      <img src="docs/screenshots/zbrush-pressed.png" alt="Studio Pro theme">
    </td>
    <td width="50%" valign="top">
      <strong>Tactile Instrument</strong> (<code>instrument</code>)<br>
      Matte carbon <code>#101011</code>, <code>Consolas</code> title, subtle <code>01</code>–<code>12</code> indices, vermilion <code>#E8522E</code> active fill.<br><br>
      <img src="docs/screenshots/preset-instrument.png" alt="Tactile Instrument theme">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>Avionics HUD</strong> (<code>avionics</code>)<br>
      Obsidian <code>#090D13</code>, <code>Bahnschrift</code> title, 45° chamfered caps, corner brackets, amber <code>#E6A22E</code> press fill.<br><br>
      <img src="docs/screenshots/preset-avionics.png" alt="Avionics HUD theme">
    </td>
    <td width="50%" valign="top">
      <strong>Monolith OLED</strong> (<code>monolith</code>)<br>
      <code>#070709</code> ground, <code>hairline_matrix</code> grid (zero idle card borders), <code>R P D</code> flags, <code>#E8EAEF</code> press fill.<br><br>
      <img src="docs/screenshots/preset-monolith.png" alt="Monolith OLED theme">
    </td>
  </tr>
</table>

## Build and launch

```powershell
cargo test
cargo build --release --locked
.\target\release\sme-orbital-hud.exe
```

On first launch, SME Orbital HUD locates `3DxWinCore` automatically, sets stock `3DxVirtualLCD` animation frame counts to `1` inside `user.config` (eliminating multi-frame transitions safely), enables Windows startup auto-launch (`--minimized`, toggleable in **System & startup**), initializes `%LOCALAPPDATA%\3Dconnexion\DarkMode\state.toml`, and opens the two-pane workbench.

Click any of the 12 physical key positions directly on the `640×150` bezel preview to test pressed styling live. Close the editor window (or click **App → Close to Tray**) to unload the UI/GPU surface completely while the Win32 tray daemon continues rendering; use **App → Quit** (or the tray menu) to exit both. Use **Disable Stock LCD (UAC)** in **System & startup** (or the warning banner) to stop `3DxVirtualLCD.exe` and rename it to `3DxVirtualLCD.exe.bak` so `3DxService` cannot relaunch it on reboot; **Restore Stock LCD (UAC)** renames `.bak` back to `.exe` anytime.

<details>
<summary>CLI options, configuration paths, and stock driver restore</summary>

```text
--minimized / --tray      Run only the headless Win32 tray daemon (zero OpenGL/VRAM; used by startup).
--editor                  Launch the on-demand eframe theme editor alongside the tray daemon.
--show                    Open or focus the theme editor from an already running tray daemon.
--preset <id>             Apply studio, instrument, avionics, monolith, or custom and reload.
--next                    Cycle to the next built-in preset and reload.
--restore-stock           Disable startup auto-launch, restore .bak -> .exe (UAC if disabled), restart 3DxVirtualLCD.exe, and exit.
```

Configuration is written atomically to `%LOCALAPPDATA%\3Dconnexion\DarkMode\state.toml`, with saved custom presets stored under `themes\*.toml` and diagnostics written to `hud.log`. Any existing v1 `theme.ini` is imported once automatically when `state.toml` does not exist.

</details>

## Contributing & agent onboarding

New contributors should start with [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). AI coding agents and fresh sessions should read [AGENTS.md](AGENTS.md) first for build rules, driver/COM/TIFF invariants, and Windows sandbox caveats.

## License and third-party files

Original code is under the [MIT License](LICENSE). No 3Dconnexion executables or DLLs are stored or distributed in this repository.
