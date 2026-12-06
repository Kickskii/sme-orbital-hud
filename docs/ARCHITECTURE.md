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

### Entry, IPC, and tray lifecycle (`main.rs`, `tray.rs`)

Single-instance execution is enforced through Win32 named mutex `Local\SmeOrbitalHud`. Launching a second instance with `--show` or `--preset` writes updated state if needed, signals `Local\SmeOrbitalHudShow` or `Local\SmeOrbitalHudReload`, and exits immediately.

The desktop window (`980×636` default on `eframe`/`glow`) loads `%WINDIR%\Fonts\segoeui.ttf` and `consola.ttf` into `egui` with embedded font fallbacks. Closing the window hides it to the `tray-icon` controller (`tray.rs`), which paints a dynamic 32×32 device badge reflecting `theme.tray_accent`.

### Driver integration and COM assets (`com_profile.rs`, `lcdcfg.rs`, `dxcore.rs`)

`ProfileComClient` initializes single-threaded COM (`COINIT_APARTMENTTHREADED`) and binds `TDx.ProfileServer.Manager` (`CLSID {A4231B76-79DD-4E1E-84EB-5684D74768E6}`). Its `IDeviceProfile` vtable explicitly accounts for `get_BankButtonAssignments` ahead of `get_Image` so method dispatch aligns cleanly with out-of-proc `3DxProfileServer.exe` proxies, reading raw PNG streams directly from `IUnknown` -> `IStream`.

If COM omits an application icon, `dxcore::extract_exe_icon_rgba` falls back to `ExtractIconExW` on the executable path reported in `LCDCfg.xml`. Installation discovery (`dxcore::find_3dx_win_core`) inspects `HKLM\SOFTWARE\3Dconnexion\3DxWare`, `WOW6432Node`, and standard `Program Files` paths dynamically at startup.

### Render cache and hardware TIFF writer (`renderer.rs`, `worker.rs`, `theme.rs`)

`worker.rs` caches decoded profile payloads (`raw_cache`) and theme-tinted glyph bitmaps (`render_cache`), regenerating the static `tiny-skia` base pixmap (`canvas`, `header`, matrix rules/brackets, idle keys) only when theme settings or active assignments change. During rapid key presses, only pressed key rectangles are composited atop a clone of `base_pixmap`. Rapid UI slider drags are coalesced (`50 ms`) for disk/USB output, self-write `notify` events are filtered within `250 ms`, and `is_tiff_ours` verifies metadata (`len` and `modified()`) without periodic full-file reads.

`encode_tiff_24bpp` writes an exact `Format24bppRgb` Baseline TIFF (`180`-byte IFD + either `288,000`-byte uncompressed payload or optional MSB-first LZW Compression `5` reducing frames to ~24 KB), retrying briefly on sharing violations while `3DxService.exe` reads `sp3.lcdcfg.tiff`.

> **Privilege note on `uiAccess="true"`**
>
> 3Dconnexion signs `3DxVirtualLCD.exe` with `uiAccess="true"` in its manifest. Unprivileged callers cannot spawn `uiAccess` processes via `CreateProcessW` and receive `ERROR_ACCESS_DENIED` when attempting to terminate an already elevated stock instance. Consequently, **Restore Stock 3DxVirtualLCD** (`dxcore::restart_stock_lcd`) launches it via `ShellExecuteExW("open")`, while stopping an elevated instance triggers an on-demand UAC prompt (`ShellExecuteExW("runas")` calling `--elevated-stop-stock` or `--elevated-install-logon-task`, which registers an XML Task Scheduler logon entry running `--elevated-boot-guard` to catch delayed `3DxService` spawns at login).

## Linking and OS footprint

`.cargo/config.toml` and `Cargo.toml` configure static CRT linking (`+crt-static` on MSVC targets, `-static` / `-static-libgcc` on Windows GNU targets) and embed application resources via `winres` (`build.rs`). The release executable imports only standard Windows OS DLLs (`KERNEL32`, `USER32`, `GDI32`, `ADVAPI32`, `OLE32`, `OLEAUT32`, `SHELL32`, `OPENGL32`).
