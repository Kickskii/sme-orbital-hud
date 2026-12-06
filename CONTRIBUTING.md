# Contributing to SME Orbital HUD

Thank you for helping improve **SME Orbital HUD**. Before writing code or opening a pull request, read [AGENTS.md](AGENTS.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for hardware constraints, IPC contracts, and runtime invariants.

---

## Development Environment

- **OS:** Windows 10 or Windows 11 (x64)
- **Toolchain:** Stable Rust (`edition = "2024"`) on `x86_64-pc-windows-msvc` (recommended) or `x86_64-pc-windows-gnu`, with `rc.exe` / `windres.exe` available for [build.rs](build.rs)
- **Driver (for live hardware & COM tests):** Local [3Dconnexion 3DxWare 10](https://3dconnexion.com/us/drivers/) installation

If `cargo` is not in your shell `PATH`, add `%USERPROFILE%\.cargo\bin`:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo test
cargo build --release --locked
```

---

## Workflow Tips

- **Close any running `sme-orbital-hud.exe` first:** Windows locks the running binary, causing `cargo build --release` to fail with `Access is denied (os error 5)`. Quit via the tray icon or **App → Quit** before building.
- **Inspect runtime config and logs:** Runtime files live under `%LOCALAPPDATA%\3Dconnexion\DarkMode\`:
  - `state.toml` — active theme, preset, and startup setting
  - `themes\*.toml` — saved custom themes
  - `hud.log` — startup/tray/UAC diagnostics (written when an elevated task or UI startup error occurs)
- **Test both process modes:**
  - `.\target\release\sme-orbital-hud.exe --minimized` — headless pure-Win32 tray daemon (`~17–18 MB` working set, zero OpenGL)
  - `.\target\release\sme-orbital-hud.exe` — cold launch (starts tray daemon if absent and opens the `--editor` window)

---

## Pull Request Checklist

1. **Zero 3Dconnexion binaries:** Never commit proprietary `.exe`, `.dll`, or third-party assets. Original code is licensed under [MIT](LICENSE).
2. **Clean verification:** `cargo test` passes and `cargo build --release --locked` produces **0 warnings**.
3. **Preserve driver/hardware invariants:** Keep `sp3.lcdcfg.tiff` uncompressed (`Compression = 1`, `288,180` bytes), keep `--minimized` free of OpenGL/`eframe`, and keep Task Scheduler XML encoded in UTF-16LE with BOM.
4. **Update docs when behavior changes:** Update [README.md](README.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/THEMING.md](docs/THEMING.md), or [AGENTS.md](AGENTS.md) if you add CLI flags, IPC events, theme keys, or system toggles.
