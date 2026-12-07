use std::ffi::OsStr;
use std::fs;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{BSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HWND};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_SZ, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, SW_HIDE, SW_SHOWNORMAL,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "SmeOrbitalHud";
pub const LOGON_TASK_NAME: &str = "SmeOrbitalHudStockBlocker";
pub const LEGACY_TASK_NAME: &str = "SpaceMouseDarkMode";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopResult {
    Stopped,
    NotRunning,
    NeedsElevation,
    Error(String),
}

pub fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"))
}

pub fn app_data_roaming() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Roaming"))
}

pub fn dark_mode_dir() -> PathBuf {
    local_app_data().join("3Dconnexion").join("DarkMode")
}

pub fn tdx_cfg_dir() -> PathBuf {
    local_app_data()
        .join("3Dconnexion")
        .join("3DxWare")
        .join("Cfg")
}

pub fn lcd_cfg_path() -> PathBuf {
    tdx_cfg_dir().join("LCDCfg.xml")
}

pub fn tiff_path() -> PathBuf {
    tdx_cfg_dir().join("sp3.lcdcfg.tiff")
}

pub fn legacy_theme_ini_path() -> PathBuf {
    let local_ini = dark_mode_dir().join("theme.ini");
    if local_ini.exists() {
        return local_ini;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        let sibling = parent.join("theme.ini");
        if sibling.exists() {
            return sibling;
        }
    }
    local_ini
}

pub fn find_3dx_win_core() -> Option<PathBuf> {
    let reg_paths = [
        r"SOFTWARE\3Dconnexion\3DxWare",
        r"SOFTWARE\WOW6432Node\3Dconnexion\3DxWare",
    ];
    for sub in reg_paths {
        if let Some(val) = read_reg_sz(HKEY_LOCAL_MACHINE, sub, "Home Directory") {
            let trimmed = val.trim().trim_end_matches('\\');
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }

    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(env_key) {
            let cand = PathBuf::from(base)
                .join("3Dconnexion")
                .join("3DxWare")
                .join("3DxWinCore");
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    None
}

pub fn stock_lcd_exe_path(core_dir: Option<&Path>) -> Option<PathBuf> {
    let dir = core_dir?;
    let exe = dir.join("3DxVirtualLCD.exe");
    exe.exists().then_some(exe)
}

pub fn stock_lcd_bak_path(core_dir: Option<&Path>) -> Option<PathBuf> {
    let dir = core_dir?;
    let bak = dir.join("3DxVirtualLCD.exe.bak");
    bak.exists().then_some(bak)
}

pub fn is_stock_lcd_disabled(core_dir: Option<&Path>) -> bool {
    let Some(dir) = core_dir else {
        return false;
    };
    !dir.join("3DxVirtualLCD.exe").exists()
}

pub fn is_process_running(exe_name: &str) -> bool {
    find_pids_by_name(exe_name).is_ok_and(|pids| !pids.is_empty())
}

pub fn stop_process_by_name(exe_name: &str) -> StopResult {
    let pids = match find_pids_by_name(exe_name) {
        Ok(p) => p,
        Err(e) => return StopResult::Error(e),
    };
    if pids.is_empty() {
        return StopResult::NotRunning;
    }

    let mut any_stopped = false;
    let mut denied = false;
    let mut last_err = String::new();

    for pid in pids {
        unsafe {
            match OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                Ok(handle) => {
                    let ok = TerminateProcess(handle, 0).is_ok();
                    if ok {
                        any_stopped = true;
                    } else {
                        let err = GetLastError();
                        if err == ERROR_ACCESS_DENIED {
                            denied = true;
                        } else {
                            last_err = format!("TerminateProcess failed ({:?})", err);
                        }
                    }
                    let _ = CloseHandle(handle);
                }
                Err(e) => {
                    if e.code() == ERROR_ACCESS_DENIED.into() {
                        denied = true;
                    } else {
                        last_err = e.to_string();
                    }
                }
            }
        }
    }

    if denied {
        StopResult::NeedsElevation
    } else if any_stopped {
        StopResult::Stopped
    } else if !last_err.is_empty() {
        StopResult::Error(last_err)
    } else {
        StopResult::NotRunning
    }
}

pub fn disable_stock_lcd_elevated_body() -> Result<(), String> {
    let _ = stop_process_by_name("3DxVirtualLCD.exe");
    let _ = remove_elevated_logon_task();

    let Some(dir) = find_3dx_win_core() else {
        return Err("Could not locate 3DxWinCore directory".to_string());
    };
    let exe = dir.join("3DxVirtualLCD.exe");
    if !exe.exists() {
        return Ok(());
    }
    let bak = dir.join("3DxVirtualLCD.exe.bak");
    if bak.exists() {
        let _ = fs::remove_file(&bak);
    }

    let mut last_err = None;
    for _ in 0..6 {
        match fs::rename(&exe, &bak) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        }
    }
    Err(format!(
        "Failed renaming {} to {}: {}",
        exe.display(),
        bak.display(),
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

pub fn restore_stock_lcd_file_elevated_body() -> Result<(), String> {
    let Some(dir) = find_3dx_win_core() else {
        return Err("Could not locate 3DxWinCore directory".to_string());
    };
    let exe = dir.join("3DxVirtualLCD.exe");
    if exe.exists() {
        return Ok(());
    }
    let bak = dir.join("3DxVirtualLCD.exe.bak");
    if !bak.exists() {
        return Err("Neither 3DxVirtualLCD.exe nor 3DxVirtualLCD.exe.bak exists".to_string());
    }
    fs::rename(&bak, &exe).map_err(|e| {
        format!(
            "Failed restoring {} from {}: {e}",
            exe.display(),
            bak.display()
        )
    })
}

pub fn restart_stock_lcd(core_dir: Option<&Path>) -> Result<(), String> {
    if stock_lcd_exe_path(core_dir).is_none() && stock_lcd_bak_path(core_dir).is_some() {
        match run_self_elevated("--elevated-restore-stock")? {
            true => {}
            false => {
                return Err(
                    "UAC prompt was cancelled; 3DxVirtualLCD.exe.bak remains disabled.".to_string(),
                );
            }
        }
    }
    let Some(exe) = stock_lcd_exe_path(core_dir) else {
        return Err("Could not locate 3DxVirtualLCD.exe inside 3DxWinCore".to_string());
    };
    let work_dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let exe_w = to_wide_null(exe.as_os_str());
    let dir_w = to_wide_null(work_dir.as_os_str());
    let verb_w = to_wide_null(OsStr::new("open"));

    unsafe {
        let mut sei: SHELLEXECUTEINFOW = zeroed();
        sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.lpVerb = PCWSTR(verb_w.as_ptr());
        sei.lpFile = PCWSTR(exe_w.as_ptr());
        sei.lpDirectory = PCWSTR(dir_w.as_ptr());
        sei.nShow = SW_SHOWNORMAL.0;
        ShellExecuteExW(&mut sei)
            .map_err(|e| format!("Failed to launch 3DxVirtualLCD.exe via ShellExecute: {e}"))?;
    }
    Ok(())
}

pub fn run_self_elevated(flag: &str) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let exe_w = to_wide_null(exe.as_os_str());
    let params_w = to_wide_null(OsStr::new(flag));
    let verb_w = to_wide_null(OsStr::new("runas"));

    unsafe {
        let mut sei: SHELLEXECUTEINFOW = zeroed();
        sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS;
        sei.hwnd = HWND::default();
        sei.lpVerb = PCWSTR(verb_w.as_ptr());
        sei.lpFile = PCWSTR(exe_w.as_ptr());
        sei.lpParameters = PCWSTR(params_w.as_ptr());
        sei.nShow = SW_HIDE.0;

        if ShellExecuteExW(&mut sei).is_err() {
            let err = GetLastError();
            if err.0 == 1223 {
                return Ok(false); // User cancelled UAC
            }
            return Err(format!("Elevation failed ({:?})", err));
        }

        if !sei.hProcess.is_invalid() {
            WaitForSingleObject(sei.hProcess, INFINITE);
            let _ = CloseHandle(sei.hProcess);
        }
    }
    Ok(true)
}

/// Disables the 16-frame zoom & button press animations in 3DxVirtualLCD's `user.config` files.
/// Returns the number of config files updated.
pub fn disable_stock_animations() -> Result<usize, String> {
    let root = local_app_data().join("3Dconnexion");
    if !root.exists() {
        return Ok(0);
    }

    let mut configs = Vec::new();
    collect_virtual_lcd_user_configs(&root, &mut configs);
    let mut updated = 0usize;

    for path in configs {
        let Ok(xml) = fs::read_to_string(&path) else {
            continue;
        };
        if !xml.contains("TDx.VirtualLCD.Properties.Settings") {
            continue;
        }
        let patched = patch_animation_settings_xml(&xml);
        if patched != xml {
            fs::write(&path, patched).map_err(|e| format!("Failed updating {:?}: {e}", path))?;
            updated += 1;
        }
    }
    Ok(updated)
}

fn collect_virtual_lcd_user_configs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            if dir == local_app_data().join("3Dconnexion") {
                if name.starts_with("3DxVirtualLCD.exe_Url_") {
                    collect_virtual_lcd_user_configs(&p, out);
                }
            } else {
                collect_virtual_lcd_user_configs(&p, out);
            }
        } else if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("user.config")) {
            out.push(p);
        }
    }
}

fn patch_animation_settings_xml(xml: &str) -> String {
    let setting_names = [
        "SME_ZoomOutFrames",
        "SME_ZoomInFrames",
        "SME_ButtonPressFrames",
        "SME_ButtonReleaseFrames",
    ];
    let mut out = xml.to_string();
    let mut missing = Vec::new();

    for name in setting_names {
        let marker = format!("name=\"{name}\"");
        if let Some(idx) = out.find(&marker) {
            if let Some(val_start) = out[idx..].find("<value>")
                && let Some(val_end) = out[idx + val_start + 7..].find("</value>")
            {
                let abs_start = idx + val_start + 7;
                let abs_end = abs_start + val_end;
                out.replace_range(abs_start..abs_end, "1");
            }
        } else {
            missing.push(name);
        }
    }

    if !missing.is_empty()
        && let Some(close_idx) = out.find("</TDx.VirtualLCD.Properties.Settings>")
    {
        let mut insert = String::new();
        for name in missing {
            insert.push_str(&format!(
                "            <setting name=\"{name}\" serializeAs=\"String\">\r\n                <value>1</value>\r\n            </setting>\r\n"
            ));
        }
        out.insert_str(close_idx, &insert);
    }

    out
}

pub fn is_startup_enabled() -> bool {
    read_reg_sz(HKEY_CURRENT_USER, RUN_KEY_PATH, RUN_VALUE_NAME).is_some()
}

pub fn set_startup_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let cmd = format!("\"{}\" --minimized", exe.display());
        write_reg_sz(HKEY_CURRENT_USER, RUN_KEY_PATH, RUN_VALUE_NAME, &cmd)?;
        remove_legacy_startup_shortcut();
        Ok(())
    } else {
        delete_reg_value(HKEY_CURRENT_USER, RUN_KEY_PATH, RUN_VALUE_NAME)?;
        remove_legacy_startup_shortcut();
        Ok(())
    }
}

pub fn remove_legacy_startup_shortcut() {
    let startup = app_data_roaming()
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup");
    for name in ["SpaceMouseDarkMode.lnk", "SME Orbital HUD.lnk"] {
        let p = startup.join(name);
        if p.exists() {
            let _ = fs::remove_file(p);
        }
    }
}

pub fn is_logon_task_installed() -> bool {
    for name in [LOGON_TASK_NAME, LEGACY_TASK_NAME] {
        let Ok(out) = Command::new("schtasks")
            .args(["/Query", "/TN", name])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        else {
            continue;
        };
        if out.status.success() {
            return true;
        }
    }
    false
}

fn build_logon_task_xml_utf16le(exe: &Path) -> Vec<u8> {
    let exe_escaped = exe
        .display()
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");

    // Windows Task Scheduler XML (/Create /XML) requires UTF-16LE with BOM when importing
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
      <Enabled>true</Enabled>\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>HighestAvailable</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>true</AllowHardTerminate>\r\n\
    <StartWhenAvailable>true</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>true</Hidden>\r\n\
    <ExecutionTimeLimit>PT2M</ExecutionTimeLimit>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{exe_escaped}</Command>\r\n\
      <Arguments>--elevated-boot-guard</Arguments>\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    );

    let mut bytes = Vec::with_capacity(2 + xml.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM
    for unit in xml.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

pub fn install_elevated_logon_task() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let xml_bytes = build_logon_task_xml_utf16le(&exe);

    let dir = dark_mode_dir();
    let _ = fs::create_dir_all(&dir);
    let xml_path = dir.join("logon-task.xml");
    fs::write(&xml_path, &xml_bytes).map_err(|e| format!("write task xml: {e}"))?;

    let out = Command::new("schtasks")
        .args([
            "/Create",
            "/TN",
            LOGON_TASK_NAME,
            "/XML",
            &xml_path.to_string_lossy(),
            "/F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("schtasks failed: {e}"))?;

    let _ = fs::remove_file(&xml_path);

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Err(if !stderr.is_empty() { stderr } else { stdout });
    }
    let _ = Command::new("schtasks")
        .args(["/Delete", "/TN", LEGACY_TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    Ok(())
}

pub fn remove_elevated_logon_task() -> Result<(), String> {
    for name in [LOGON_TASK_NAME, LEGACY_TASK_NAME] {
        let _ = Command::new("schtasks")
            .args(["/Delete", "/TN", name, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    Ok(())
}

/// Extracts an icon bitmap (RGBA bytes, width, height) from a Windows `.exe` for header display.
pub fn extract_exe_icon_rgba(exe_path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    if !exe_path.exists() {
        return None;
    }
    let path_w = to_wide_null(exe_path.as_os_str());
    unsafe {
        let mut small_icon: HICON = zeroed();
        let mut large_icon: HICON = zeroed();
        let count = ExtractIconExW(
            PCWSTR(path_w.as_ptr()),
            0,
            Some(&mut large_icon),
            Some(&mut small_icon),
            1,
        );
        if count == 0 {
            return None;
        }
        let chosen = if !small_icon.is_invalid() {
            small_icon
        } else {
            large_icon
        };
        let res = hicon_to_rgba(chosen);
        if !small_icon.is_invalid() {
            let _ = DestroyIcon(small_icon);
        }
        if !large_icon.is_invalid() {
            let _ = DestroyIcon(large_icon);
        }
        res
    }
}

unsafe fn hicon_to_rgba(hicon: HICON) -> Option<(Vec<u8>, u32, u32)> {
    if hicon.is_invalid() {
        return None;
    }
    unsafe {
        let mut info: ICONINFO = zeroed();
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let hbm = if !info.hbmColor.is_invalid() {
            info.hbmColor
        } else {
            info.hbmMask
        };
        let mut bmp: BITMAP = zeroed();
        let got = GetObjectW(
            hbm.into(),
            size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut _),
        );
        if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            if !info.hbmColor.is_invalid() {
                let _ = DeleteObject(info.hbmColor.into());
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(info.hbmMask.into());
            }
            return None;
        }

        let w = bmp.bmWidth as u32;
        let h = bmp.bmHeight as u32;
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w as i32;
        bi.bmiHeader.biHeight = -(h as i32); // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;

        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let hdc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            hdc,
            hbm,
            0,
            h,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);

        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor.into());
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }

        if lines == 0 {
            return None;
        }

        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2); // BGRA -> RGBA
        }
        Some((bgra, w, h))
    }
}

fn find_pids_by_name(exe_name: &str) -> Result<Vec<u32>, String> {
    let mut pids = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|e| format!("CreateToolhelp32Snapshot: {e}"))?;
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case(exe_name) {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    Ok(pids)
}

fn read_reg_sz(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let sub_w = to_wide_null(OsStr::new(subkey));
    let val_w = to_wide_null(OsStr::new(value_name));
    unsafe {
        let mut hkey: HKEY = zeroed();
        if RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut buf = vec![0u16; 512];
        let mut byte_len = (buf.len() * 2) as u32;
        let status = RegQueryValueExW(
            hkey,
            PCWSTR(val_w.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        );
        let _ = RegCloseKey(hkey);
        if status.is_err() {
            return None;
        }
        let char_len = (byte_len as usize) / 2;
        let slice = &buf[..char_len.min(buf.len())];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Some(String::from_utf16_lossy(&slice[..end]))
    }
}

fn write_reg_sz(root: HKEY, subkey: &str, value_name: &str, data: &str) -> Result<(), String> {
    let sub_w = to_wide_null(OsStr::new(subkey));
    let val_w = to_wide_null(OsStr::new(value_name));
    let data_w = to_wide_null(OsStr::new(data));
    unsafe {
        let mut hkey: HKEY = zeroed();
        RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_SET_VALUE, &mut hkey)
            .ok()
            .map_err(|e| format!("RegOpenKeyExW failed: {e}"))?;
        let bytes = std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2);
        let status = RegSetValueExW(hkey, PCWSTR(val_w.as_ptr()), Some(0), REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
        status.ok().map_err(|e| format!("RegSetValueExW failed: {e}"))
    }
}

fn delete_reg_value(root: HKEY, subkey: &str, value_name: &str) -> Result<(), String> {
    let sub_w = to_wide_null(OsStr::new(subkey));
    let val_w = to_wide_null(OsStr::new(value_name));
    unsafe {
        let mut hkey: HKEY = zeroed();
        if RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_SET_VALUE, &mut hkey).is_err() {
            return Ok(());
        }
        let _ = RegDeleteValueW(hkey, PCWSTR(val_w.as_ptr()));
        let _ = RegCloseKey(hkey);
    }
    Ok(())
}

pub fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn open_folder_in_explorer(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    let _ = Command::new("explorer.exe").arg(dir).spawn();
}

pub fn bstr_to_string(b: &BSTR) -> String {
    String::from_utf16_lossy(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_patch_sets_existing_and_adds_missing() {
        let sample = r#"<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <userSettings>
    <TDx.VirtualLCD.Properties.Settings>
      <setting name="SME_ZoomOutFrames" serializeAs="String">
        <value>16</value>
      </setting>
      <setting name="SME_ZoomInFrames" serializeAs="String">
        <value>0</value>
      </setting>
    </TDx.VirtualLCD.Properties.Settings>
  </userSettings>
</configuration>"#;
        let patched = patch_animation_settings_xml(sample);
        assert!(patched.contains("name=\"SME_ZoomOutFrames\""));
        assert!(patched.contains("<value>1</value>"));
        assert!(!patched.contains("<value>16</value>"));
        assert!(!patched.contains("<value>0</value>"));
        assert!(patched.contains("name=\"SME_ButtonPressFrames\""));
        assert!(patched.contains("name=\"SME_ButtonReleaseFrames\""));
    }

    #[test]
    fn solves_3dx_win_core_if_installed() {
        if let Some(dir) = find_3dx_win_core() {
            assert!(dir.exists());
        }
    }

    #[test]
    fn logon_task_xml_is_utf16le_with_bom() {
        let raw = build_logon_task_xml_utf16le(Path::new(r"C:\Tools\A&B\sme-orbital-hud.exe"));
        assert_eq!(&raw[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let decoded = String::from_utf16(&units).expect("valid utf16");
        assert!(decoded.starts_with("<?xml version=\"1.0\" encoding=\"UTF-16\"?>"));
        assert!(decoded.contains("<Command>C:\\Tools\\A&amp;B\\sme-orbital-hud.exe</Command>"));
        assert!(decoded.contains("<Arguments>--elevated-boot-guard</Arguments>"));
        assert!(decoded.contains("<RunLevel>HighestAvailable</RunLevel>"));
    }
}
