# Architecture

SME Orbital HUD replaces only 3Dconnexion's stock `3DxVirtualLCD.exe` frame generator while `3DxService.exe` and `3DxProfileServer.exe` keep managing USB device transport, application focus tracking, and SpaceMouse profiles.

---

## Data flow

```text
  %LOCALAPPDATA%\3Dconnexion\3DxWare\Cfg\LCDCfg.xml
        │
        │  `notify` watcher -> `quick-xml` parser (`lcdcfg.rs`)
        │  Extracts active app, Rot/Pan/Dom locks, <Button><Pressed>
        ▼
  3DxProfileServer.exe LocalServer32 (`com_profile.rs`)
        │
        │  `IManager::get_ActiveProfile("c633")`
        │  Extracts localized labels + `IStream*` PNG bytes (`IButton::get_Image`)
        ▼
  HudRenderer (`renderer.rs`: `tiny-skia` + `cosmic-text`)
        │
        │  Static cached `base_pixmap` + dynamic pressed-key rect composite
        │  `TiffEncoderScratch` reuses RGB + output buffers (0 per-frame allocs)
        │  Writes 288,180-byte uncompressed 24-bpp Baseline TIFF (Compression = 1)
        ▼
  %LOCALAPPDATA%\3Dconnexion\3DxWare\Cfg\sp3.lcdcfg.tiff
        │
        ▼
  3DxService.exe -> HIDDev.dll (`CWinUSBLCDMgr` / `WINUSBLCD.cpp`)
        │
        │  `SendTIFFFileToDevice` -> `LCD_Send_Header_comp` (`WinUsb_WritePipe` Bulk OUT)
        ▼
  SpaceMouse Enterprise LCD (640×150)
```

`LCDCfg.xml` reports key actuations in two places: `<InfoLine><ButtonPressed>` (which `3DxService.exe` keeps populated for roughly 1–2 seconds after release) and per-button `<Button><Pressed>true</Pressed>` elements under `<Device>`. `lcdcfg.rs` ignores `InfoLine.ButtonPressed` and tracks per-button `<Pressed>` elements directly so hardware updates match physical press and release timing cleanly.

---

## Runtime boundaries and source map

### Entry, IPC, and two-process tray lifecycle (`main.rs`, `tray.rs`, `app.rs`)

Runtime duties are split across two lightweight processes sharing the same executable:

- **Tray daemon (`--minimized` / `--tray`):** Acquires Win32 named mutex `Local\SmeOrbitalHud`, runs `run_first_launch_setup` (on first launch/cold start), starts `WorkerHandle` with `write_hardware_tiff = true`, creates `TrayController` (`tray-icon`), and enters a pure-Win32 `MsgWaitForMultipleObjectsEx(..., INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)` loop. Because no `eframe`/OpenGL window is created, the idle daemon avoids loading GPU ICDs (`atio6axx.dll`) and holds **zero VRAM** (`~17–18 MB` working set / `~5 MB` private).
- **On-demand desktop editor (`--editor` or `--show` / cold launch):** Acquires `Local\SmeOrbitalHudEditor`, opens the `980×636` `eframe`/`glow` window (`%WINDIR%\Fonts\segoeui.ttf` and `consola.ttf`), and runs a preview-only `WorkerHandle` (`write_hardware_tiff = false`). Slider/color edits save atomically to `state.toml` and coalesce a `50 ms` debounced `Local\SmeOrbitalHudReload` signal to the daemon (flushed immediately on preset switches or window close). Closing the window (`[X]` or **App → Close to Tray**) terminates the editor process so OpenGL/VRAM resources unload completely while the daemon remains resident.

| Kernel Object Name | Kind | Purpose |
| --- | --- | --- |
| `Local\SmeOrbitalHud` | Named Mutex | Enforces single tray daemon instance |
| `Local\SmeOrbitalHudEditor` | Named Mutex | Enforces single desktop editor window |
| `Local\SmeOrbitalHudShow` | Auto-reset Event | Prompts daemon to spawn or focus `--editor` |
| `Local\SmeOrbitalHudReload` | Auto-reset Event | Instructs daemon to reload `state.toml` & re-render TIFF |
| `Local\SmeOrbitalHudPause` | Auto-reset Event | Pauses daemon `sp3.lcdcfg.tiff` writes (when restoring stock LCD) |
| `Local\SmeOrbitalHudResume` | Auto-reset Event | Resumes daemon `sp3.lcdcfg.tiff` writes |
| `Local\SmeOrbitalHudQuit` | Auto-reset Event | Shuts down daemon cleanly (and triggers `EditorQuit`) |
| `Local\SmeOrbitalHudEditorFocus` | Auto-reset Event | Raises & focuses existing editor window |
| `Local\SmeOrbitalHudEditorReload` | Auto-reset Event | Syncs editor UI state after daemon tray preset changes |
| `Local\SmeOrbitalHudEditorQuit` | Auto-reset Event | Closes open editor when user quits from tray menu |

### Desktop workbench UI (`app.rs`, `tray.rs`)

- **Left preset rail:** Built-in presets (`Studio Pro`, `Tactile Instrument`, `Avionics HUD`, `Monolith OLED`), custom `.toml` library save/select/delete, and live footer telemetry (`Profile`, `Driver: COM live / Fallback`, `Stock LCD: Disabled (.bak) / Enabled (idle) / Running`).
- **Interactive hardware stage:** `640×150` live bezel preview (`1×` / `1.25×` zoom, clickable key simulation via `WorkerCommand::SetSimulatedPress`, `Refresh`) with an above-stage warning banner whenever `3DxVirtualLCD.exe` is running or still enabled on disk (not renamed `.bak`).
- **Workbench tabs:**
  - **Quick tune:** 4 paired surface swatches (`Canvas`, `Keycap`, `Text`, `Accent`), deck layout (`Keycaps` / `Hairline matrix`), header font, axis lock filter style, corner radius slider (`0.0..=10.0`), and 6 hardware layout toggles.
  - **All colors:** Full 19-token hex palette editor plus `bright pressed icon` inversion toggle.
  - **System & startup:** Status & controls for **Stock `3DxVirtualLCD.exe`** (`Disable Stock LCD (UAC)` / `Restore Stock LCD (UAC)` renaming `.exe` ↔ `.bak`), **Launch at Windows login** (`HKCU\...\Run\SmeOrbitalHud`), **Open Config Folder**, and **Set 1-Frame Transitions** (plus cleanup button if a legacy `SmeOrbitalHudStockBlocker` task exists).
- **Top bar:** `Import`, `Export`, `Restore` menu (`Restore Current Preset Defaults`, `Reset Theme to Studio Pro Default`, `Restore Stock 3DxVirtualLCD & Revert Startup`), and `App` menu (`Open Config Folder`, `Close to Tray`, `Quit`).

### Driver integration and COM assets (`com_profile.rs`, `lcdcfg.rs`, `dxcore.rs`)

`ProfileComClient` initializes single-threaded COM (`COINIT_APARTMENTTHREADED`) and binds `TDx.ProfileServer.Manager` (`CLSID {A4231B76-79DD-4E1E-84EB-5684D74768E6}`). Its `IDeviceProfile` vtable explicitly declares `get_BankButtonAssignments` ahead of `get_Image` so method dispatch aligns cleanly with out-of-proc `3DxProfileServer.exe` proxies, reading raw PNG streams via `IUnknown` -> `IStream`.

If COM omits an application icon, `dxcore::extract_exe_icon_rgba` falls back to `ExtractIconExW` on the executable path reported in `LCDCfg.xml`. Installation discovery (`dxcore::find_3dx_win_core`) checks `HKLM\SOFTWARE\3Dconnexion\3DxWare`, `WOW6432Node`, and standard `Program Files` paths at startup.

### Render cache and hardware TIFF writer (`renderer.rs`, `worker.rs`, `theme.rs`)

`worker.rs` caches decoded COM payloads (`raw_cache`) and theme-tinted glyph bitmaps (`render_cache`), loading only the six HUD `.ttf` files explicitly into `cosmic_text::FontSystem::new_with_fonts` (`segoeui.ttf`, `seguisb.ttf`, `segoeuib.ttf`, `consola.ttf`, `consolab.ttf`, `bahnschrift.ttf`) instead of scanning `C:\Windows\Fonts`.

The static CPU `tiny-skia` `base_pixmap` (`384,000` bytes = `~375 KiB`) is regenerated only on theme edits or profile/bank switches; during key presses, only pressed key rectangles are composited atop a clone of `base_pixmap`. Self-write `notify` events are filtered within `250 ms`, and `is_tiff_ours` verifies file ownership via `len` and `modified()` metadata rather than reading `sp3.lcdcfg.tiff` back.

`encode_tiff_24bpp_into` reuses `TiffEncoderScratch` (`rgb` + output `Vec<u8>`) to write a `Format24bppRgb` Baseline TIFF (`180`-byte IFD + `288,000`-byte uncompressed `Compression = 1` strip) with zero per-frame heap allocations, retrying briefly on sharing violations while `HIDDev.dll` reads `sp3.lcdcfg.tiff`. Inspecting `HIDDev.dll` (`WINUSBLCD.cpp`) and testing live SpaceMouse Enterprise hardware established that `HIDDev.dll` expects uncompressed `Compression = 1` strips on disk (LZW `Compression = 5` strips are treated verbatim as raw pixels, producing static noise) and compresses USB Bulk OUT frames itself via `LCD_Send_Header_comp` / `WinUsb_WritePipe`.

---

## Privilege model (`uiAccess="true"`) and CLI interface

3Dconnexion signs `3DxVirtualLCD.exe` with `uiAccess="true"` in its manifest. Unprivileged callers cannot spawn `uiAccess` processes via `CreateProcessW` and receive `ERROR_ACCESS_DENIED` when terminating an elevated stock instance. Consequently:

- **Stopping & disabling stock LCD (`dxcore::run_self_elevated`)** elevates via `ShellExecuteExW("runas")` (`--elevated-disable-stock`), terminates any running `3DxVirtualLCD.exe`, removes any legacy logon task, and renames `3DxVirtualLCD.exe` → `3DxVirtualLCD.exe.bak` so `3DxService` cannot relaunch it across reboots or focus changes. If `3DxVirtualLCD.exe` is still present on disk (fresh install or 3DxWare update), the UI warns and offers **Disable on Disk (UAC)**.
- **Restarting stock LCD (`dxcore::restart_stock_lcd`)** prompts UAC (`--elevated-restore-stock`) to rename `3DxVirtualLCD.exe.bak` → `3DxVirtualLCD.exe` if needed, then launches `3DxVirtualLCD.exe` via `ShellExecuteExW("open")`.
- *(Legacy note: `--elevated-install-logon-task` and `--elevated-boot-guard` remain supported in CLI; `build_logon_task_xml_utf16le` encodes Task Scheduler XML as UTF-16LE with `0xFF 0xFE` BOM to avoid `(1,40)::ERROR: unable to switch the encoding`.)* Errors from elevated helpers are logged to `%LOCALAPPDATA%\3Dconnexion\DarkMode\hud.log`.

| CLI Flag | Scope | Behavior |
| --- | --- | --- |
| `--minimized`, `--tray` | User / Startup | Run pure-Win32 tray daemon only (`Local\SmeOrbitalHud`) |
| `--editor` | User / Internal | Ensure daemon is running and open `--editor` window |
| `--show` | User | Focus existing `--editor` or signal daemon to open it; cold-starts both if daemon inactive |
| `--preset <id>` / `--next` | User | Persist built-in preset or cycle next, reload running daemon/editor, and exit |
| `--restore-stock` | User | Disable `HKCU\...\Run` startup, restore `.bak` -> `.exe` (UAC if renamed), relaunch `3DxVirtualLCD.exe`, and exit |
| `--elevated-disable-stock` | Internal (`runas`) | Stop `3DxVirtualLCD.exe`, remove legacy logon task, and rename `.exe` -> `.bak` |
| `--elevated-restore-stock` | Internal (`runas`) | Rename `3DxVirtualLCD.exe.bak` -> `3DxVirtualLCD.exe` |
| `--elevated-stop-stock` | Internal (`runas`) | Stop elevated `3DxVirtualLCD.exe` without renaming |
| `--elevated-install-logon-task` | Internal (`runas`) | Stop `3DxVirtualLCD.exe` and register `SmeOrbitalHudStockBlocker` |
| `--elevated-remove-logon-task` | Internal (`runas`) | Delete `SmeOrbitalHudStockBlocker` (and legacy `SpaceMouseDarkMode` task) |
| `--elevated-boot-guard` | Scheduled Task | Watch up to 45s at login and terminate delayed `3DxVirtualLCD.exe` spawns |

---

## Linking and OS footprint

`.cargo/config.toml` and `Cargo.toml` configure static CRT linking (`+crt-static` on MSVC targets, `-static` on Windows GNU targets) and embed procedural `.ico` + `PerMonitorV2` resources via `winres` ([build.rs](../build.rs)). The release executable imports only standard Windows OS DLLs (`KERNEL32`, `USER32`, `GDI32`, `ADVAPI32`, `OLE32`, `OLEAUT32`, `SHELL32`, `OPENGL32`).
