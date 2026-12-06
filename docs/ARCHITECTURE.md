# Architecture

SME Orbital HUD replaces only 3Dconnexion's stock `3DxVirtualLCD.exe` frame generator while `3DxService.exe` and `3DxProfileServer.exe` keep managing USB device transport, application focus tracking, and SpaceMouse profiles.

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
        │  Static cached base pixmap + fast dynamic pressed-key layer
        │  Writes 288,180-byte uncompressed 24-bpp Baseline TIFF
        ▼
  %LOCALAPPDATA%\3Dconnexion\3DxWare\Cfg\sp3.lcdcfg.tiff
        │
        ▼
  3DxService.exe (`CWinUSBLCDMgr`) ──► SpaceMouse Enterprise LCD
```

`LCDCfg.xml` reports key actuations in two places: `<InfoLine><ButtonPressed>` (which `3DxService.exe` keeps populated for roughly 1–2 seconds after release) and per-button `<Button><Pressed>true</Pressed>` elements. `lcdcfg.rs` ignores `InfoLine.ButtonPressed` and tracks `<Button>` elements directly so hardware updates match physical press and release timing cleanly.

## Runtime boundaries and source map

### Entry, IPC, and tray lifecycle (`main.rs`, `tray.rs`, `app.rs`)

Runtime duties are split across two lightweight processes sharing the same executable:

- **Tray daemon (`--minimized` / `--tray`):** Acquires Win32 named mutex `Local\SmeOrbitalHud`, runs a pure-Win32 `MsgWaitForMultipleObjectsEx` event loop with `tray-icon` and `WorkerHandle` (`write_hardware_tiff = true`), and waits on kernel named events (`Show`, `Reload`, `Pause`, `Resume`, `Quit`). Because it creates no OpenGL context, the idle daemon avoids loading GPU ICDs (`atio6axx.dll`) and holds **zero VRAM** (`~17 MB` working set / `~5 MB` private).
- **On-demand desktop editor (`--editor` or `--show`):** Acquires `Local\SmeOrbitalHudEditor`, opens the `980×636` `eframe`/`glow` window (`%WINDIR%\Fonts\segoeui.ttf` and `consola.ttf`), and runs a preview-only `WorkerHandle` (`write_hardware_tiff = false`) while debouncing edits (`50 ms`) and signaling `Local\SmeOrbitalHudReload` to the daemon. Closing the window shuts down the editor process completely so GPU/OpenGL resources unload immediately while the tray daemon stays resident.

### Driver integration and COM assets (`com_profile.rs`, `lcdcfg.rs`, `dxcore.rs`)

`ProfileComClient` initializes single-threaded COM (`COINIT_APARTMENTTHREADED`) and binds `TDx.ProfileServer.Manager` (`CLSID {A4231B76-79DD-4E1E-84EB-5684D74768E6}`). Its `IDeviceProfile` vtable explicitly accounts for `get_BankButtonAssignments` ahead of `get_Image` so method dispatch aligns cleanly with out-of-proc `3DxProfileServer.exe` proxies, reading raw PNG streams directly from `IUnknown` -> `IStream`.

If COM omits an application icon, `dxcore::extract_exe_icon_rgba` falls back to `ExtractIconExW` on the executable path reported in `LCDCfg.xml`. Installation discovery (`dxcore::find_3dx_win_core`) inspects `HKLM\SOFTWARE\3Dconnexion\3DxWare`, `WOW6432Node`, and standard `Program Files` paths dynamically at startup.

### Render cache and hardware TIFF writer (`renderer.rs`, `worker.rs`, `theme.rs`)

`worker.rs` caches decoded profile payloads (`raw_cache`) and theme-tinted glyph bitmaps (`render_cache`), loading only the six HUD font files explicitly into `cosmic-text::FontSystem::new_with_fonts` instead of scanning the system font directory. The static CPU `tiny-skia` base pixmap (`canvas`, `header`, matrix rules/brackets, idle keys) is regenerated only when theme settings or active assignments change; during key presses, only pressed key rectangles are composited atop a clone of `base_pixmap`. Rapid UI slider drags are coalesced (`50 ms`) for disk/USB output, self-write `notify` events are filtered within `250 ms`, and `is_tiff_ours` verifies metadata (`len` and `modified()`) without periodic full-file reads.

`encode_tiff_24bpp_into` reuses `TiffEncoderScratch` (`rgb` + output `Vec<u8>`) to write an exact `Format24bppRgb` Baseline TIFF (`180`-byte IFD + `288,000`-byte uncompressed `Compression = 1` payload) with zero per-frame heap allocations, retrying briefly on sharing violations while `3DxService.exe` / `HIDDev.dll` reads `sp3.lcdcfg.tiff` (`HIDDev.dll` expects uncompressed TIFF strips on disk and compresses USB Bulk OUT packets itself via `LCD_Send_Header_comp`).

> **Privilege note on `uiAccess="true"`**
>
> 3Dconnexion signs `3DxVirtualLCD.exe` with `uiAccess="true"` in its manifest. Unprivileged callers cannot spawn `uiAccess` processes via `CreateProcessW` and receive `ERROR_ACCESS_DENIED` when attempting to terminate an already elevated stock instance. Consequently, **Restore Stock 3DxVirtualLCD** (`dxcore::restart_stock_lcd`) launches it via `ShellExecuteExW("open")`, while stopping an elevated instance triggers an on-demand UAC prompt (`ShellExecuteExW("runas")` calling `--elevated-stop-stock` or `--elevated-install-logon-task`, which registers an XML Task Scheduler logon entry running `--elevated-boot-guard` to catch delayed `3DxService` spawns at login).

## Linking and OS footprint

`.cargo/config.toml` and `Cargo.toml` configure static CRT linking (`+crt-static` on MSVC targets, `-static` / `-static-libgcc` on Windows GNU targets) and embed application resources via `winres` (`build.rs`). The release executable imports only standard Windows OS DLLs (`KERNEL32`, `USER32`, `GDI32`, `ADVAPI32`, `OLE32`, `OLEAUT32`, `SHELL32`, `OPENGL32`).
