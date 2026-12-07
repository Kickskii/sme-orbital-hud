# AGENTS.md — Contributor & AI Agent Handoff Guide

Operational reference for human contributors and AI coding agents working in `sme-orbital-hud`. Keep changes minimal, idiomatic Rust, and strictly Windows-native with **zero redistributed 3Dconnexion binaries** in version control.

---

## 1. Quick Context & Runtime Model

**SME Orbital HUD** replaces only 3Dconnexion's stock `3DxVirtualLCD.exe` white-screen renderer on Windows 10/11 x64 for the **SpaceMouse Enterprise (`PID:C633`)**, while leaving `3DxService.exe` and `3DxProfileServer.exe` untouched so CAD plugins keep running.

Runtime execution is split across two processes from one binary (`sme-orbital-hud.exe`):

| Mode | CLI Flag | Win32 Mutex | Role | GPU / Memory Profile |
| --- | --- | --- | --- | --- |
| **Tray Daemon** | `--minimized` / `--tray` | `Local\SmeOrbitalHud` | Pure Win32 `MsgWaitForMultipleObjectsEx` loop + `tray-icon` + `WorkerHandle` (`write_hardware_tiff = true`) | Zero OpenGL / zero VRAM (`~17–18 MB` WS, `~5 MB` private) |
| **Theme Editor** | `--editor` (or cold launch / `--show`) | `Local\SmeOrbitalHudEditor` | On-demand `eframe`/`glow` window + preview-only `WorkerHandle` (`write_hardware_tiff = false`) | Allocates OpenGL UI only while open; exits completely on close |

---

## 2. Build, Test & Environment Gotchas

### Toolchain & Verification

If `cargo` is not on the default shell `PATH`, prepend `%USERPROFILE%\.cargo\bin`:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo test
cargo build --release --locked
```

- All checks must compile cleanly with **zero warnings**.
- `build.rs` embeds an icon and `PerMonitorV2` `asInvoker` manifest via `winres` when `rc.exe` or `windres.exe` is present.
- `.cargo/config.toml` statically links the CRT (`+crt-static` on MSVC, `-static` on GNU).

### Rebuilding While Running (`os error 5`)

The user's Windows startup entry (`HKCU\...\Run\SmeOrbitalHud`) typically points directly to `target\release\sme-orbital-hud.exe --minimized`. If `cargo build --release` fails with `Access is denied (os error 5)`, signal a graceful shutdown via `Local\SmeOrbitalHudQuit` (or ask the user to click **Quit**) before rebuilding.

### Sandboxed / Isolated Agent Shells on Windows

If your shell runs inside an isolated Win32 desktop (`exebox-*`) or Job Object:
1. Launching `sme-orbital-hud.exe` from the agent shell places its window and tray icon on the hidden desktop instead of `WinSta0\Default`, and the Job Object kills child processes when the shell exits.
2. However, Win32 named mutexes (`Local\SmeOrbitalHud`, `Local\SmeOrbitalHudEditor`) are session-scoped (`Session 1`), so a daemon started inside the agent shell **blocks the user's real desktop launch** while alive. Always stop any test instance cleanly (via `Local\SmeOrbitalHudQuit` or `Stop-Process`) before finishing.

---

## 3. Hard Hardware & OS Invariants (Do Not Regress)

These constraints were verified empirically against local 3Dconnexion drivers and physical hardware:

1. **`sp3.lcdcfg.tiff` MUST be uncompressed 24-bpp Baseline TIFF (`Compression = 1`, `288,180` bytes).**
   - `C:\Program Files\3Dconnexion\3DxWare\3DxWinCore\UdDev\HIDDev.dll` (`SendTIFFFileToDevice` / `WINUSBLCD.cpp`) does **not** decode LZW (`Compression = 5`) strips on disk — sending LZW causes `HIDDev.dll` to push compressed bitstream bytes verbatim as raw pixels (static noise on the SpaceMouse LCD).
   - `HIDDev.dll` already compresses USB Bulk OUT packets internally (`LCD_Send_Header_comp`, `WinUsb_WritePipe`), so disk TIFFs must remain uncompressed `Format24bppRgb` (`180`-byte IFD + `288,000`-byte RGB). Keep `TiffEncoderScratch` buffer reuse in [renderer.rs](src/renderer.rs) and [worker.rs](src/worker.rs) for zero per-frame allocations.

2. **Keep the idle tray daemon completely free of OpenGL / `eframe`.**
   - Opening even a hidden `eframe`/`glow` window loads the GPU OpenGL ICD (e.g., `62+ MB` `atio6axx.dll`), allocates VRAM swapchains, and inflates idle working set from `~17 MB` to `~108 MB`. Keep all `eframe` usage strictly inside `--editor` (`run_editor_window*` in [main.rs](src/main.rs)).

3. **Explicit font loading in `HudRenderer`.**
   - [renderer.rs](src/renderer.rs) uses `cosmic_text::FontSystem::new_with_fonts` with only the 6 required Windows font files (`segoeui.ttf`, `seguisb.ttf`, `segoeuib.ttf`, `consola.ttf`, `consolab.ttf`, `bahnschrift.ttf`). Do not revert to `FontSystem::new()` (full `C:\Windows\Fonts` scan).

4. **Preserve `IDeviceProfile` COM vtable slot order.**
   - In [com_profile.rs](src/com_profile.rs), `IDeviceProfile` must declare `get_BankButtonAssignments` ahead of `get_Image` to match out-of-proc `3DxProfileServer.exe` (`LocalServer32` `CLSID {A4231B76-79DD-4E1E-84EB-5684D74768E6}`).

5. **Parse per-button `<Pressed>` tags, not `<InfoLine><ButtonPressed>`.**
   - `LCDCfg.xml` latches `<InfoLine><ButtonPressed>` for 1–2s after release. [lcdcfg.rs](src/lcdcfg.rs) reads per-`<Button><Pressed>` elements inside `<Device>` so press/release edges stay instantaneous.

6. **Task Scheduler XML MUST be UTF-16LE with BOM.**
   - `schtasks /Create /XML` rejects UTF-8 declarations with `(1,40)::ERROR: unable to switch the encoding`. [dxcore.rs](src/dxcore.rs) (`build_logon_task_xml_utf16le`) emits `encoding="UTF-16"` prefixed with `0xFF 0xFE` BOM to register task `SmeOrbitalHudStockBlocker`.

7. **`3DxVirtualLCD.exe` carries `uiAccess="true"`.**
   - Unprivileged callers get `ERROR_ACCESS_DENIED` when terminating it and cannot launch `uiAccess` binaries via `CreateProcessW`. Stopping/disabling uses `ShellExecuteExW("runas")` (`--elevated-disable-stock` stops the process, removes any legacy `SmeOrbitalHudStockBlocker` task, and renames `3DxVirtualLCD.exe` → `3DxVirtualLCD.exe.bak`); restoring uses `ShellExecuteExW("runas")` (`--elevated-restore-stock` renames `.bak` → `.exe`) followed by `ShellExecuteExW("open")`.

---

## 4. Source & Documentation Map

| File | Responsibility |
| --- | --- |
| [src/main.rs](src/main.rs) | CLI parsing, Win32 mutex/event IPC, pure-Win32 `--minimized` daemon loop, `--editor` launcher, elevated helper subcommands |
| [src/app.rs](src/app.rs) | `eframe::App` workbench UI (`Quick tune`, `All colors`, `System & startup`), preset rail, custom library, conflict banners |
| [src/worker.rs](src/worker.rs) | Background `notify` watcher + COM fetch + render loop, `50 ms` drag debounce, `250 ms` self-write ignore window |
| [src/renderer.rs](src/renderer.rs) | `tiny-skia` + `cosmic-text` `640×150` HUD compositor, cached static `base_pixmap`, `TiffEncoderScratch` `288,180`-byte TIFF writer |
| [src/com_profile.rs](src/com_profile.rs) | `COINIT_APARTMENTTHREADED` COM client for `3DxProfileServer.exe`, button labels, and PNG `IStream` decoding |
| [src/lcdcfg.rs](src/lcdcfg.rs) | `quick-xml` streaming parser for `%LOCALAPPDATA%\3Dconnexion\3DxWare\Cfg\LCDCfg.xml` |
| [src/dxcore.rs](src/dxcore.rs) | `3DxWinCore` discovery, `user.config` 1-frame patcher, `ExtractIconExW` fallback, UAC helpers, UTF-16LE Task Scheduler XML |
| [src/theme.rs](src/theme.rs) | `ThemeConfig` / `AppState` TOML persistence (`state.toml`, `themes/*.toml`), legacy `theme.ini` migration, 4 presets |
| [src/tray.rs](src/tray.rs) | `tray-icon` controller + dynamic 32×32 accent badge renderer |
| [build.rs](build.rs) | Procedural `.ico` generator + `PerMonitorV2` manifest via `winres` |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Deep-dive architecture, kernel IPC table, `HIDDev.dll` transport, privilege model |
| [docs/THEMING.md](docs/THEMING.md) | Complete TOML schema, paired UI sync rules, built-in preset tokens |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Human contributor setup, testing workflow, and PR checklist |
