#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod com_profile;
mod dxcore;
mod lcdcfg;
mod renderer;
mod theme;
mod tray;
mod worker;

use std::ffi::OsStr;
use std::fs;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use eframe::egui;
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, EVENT_MODIFY_STATE, INFINITE, SetEvent, WaitForMultipleObjects,
};
use windows::core::PCWSTR;

use crate::app::{IpcCommand, SmeOrbitalApp};
use crate::dxcore::StopResult;
use crate::theme::{AppState, PresetId, ThemeConfig};
use crate::tray::{TrayAction, TrayController};
use crate::worker::WorkerHandle;

const MUTEX_NAME: &str = r"Local\SmeOrbitalHud";
const SHOW_EVENT_NAME: &str = r"Local\SmeOrbitalHudShow";
const RELOAD_EVENT_NAME: &str = r"Local\SmeOrbitalHudReload";

struct CliOptions {
    minimized: bool,
    show: bool,
    preset: Option<PresetId>,
    next: bool,
    restore_stock: bool,
    elevated_stop_stock: bool,
    elevated_install_logon_task: bool,
    elevated_remove_logon_task: bool,
    elevated_boot_guard: bool,
}

fn parse_cli() -> CliOptions {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = CliOptions {
        minimized: false,
        show: false,
        preset: None,
        next: false,
        restore_stock: false,
        elevated_stop_stock: false,
        elevated_install_logon_task: false,
        elevated_remove_logon_task: false,
        elevated_boot_guard: false,
    };

    let mut i = 0;
    while i < args.len() {
        let a = args[i].trim();
        if a.eq_ignore_ascii_case("--minimized") || a.eq_ignore_ascii_case("--tray") {
            opts.minimized = true;
        } else if a.eq_ignore_ascii_case("--show") {
            opts.show = true;
        } else if a.eq_ignore_ascii_case("--next") {
            opts.next = true;
        } else if a.eq_ignore_ascii_case("--restore-stock") {
            opts.restore_stock = true;
        } else if a.eq_ignore_ascii_case("--elevated-stop-stock") {
            opts.elevated_stop_stock = true;
        } else if a.eq_ignore_ascii_case("--elevated-install-logon-task") {
            opts.elevated_install_logon_task = true;
        } else if a.eq_ignore_ascii_case("--elevated-remove-logon-task") {
            opts.elevated_remove_logon_task = true;
        } else if a.eq_ignore_ascii_case("--elevated-boot-guard") {
            opts.elevated_boot_guard = true;
        } else if (a.eq_ignore_ascii_case("--preset") || a.eq_ignore_ascii_case("-preset"))
            && i + 1 < args.len()
        {
            opts.preset = PresetId::parse_str(&args[i + 1]);
            i += 1;
        } else if let Some(val) = a.strip_prefix("--preset=") {
            opts.preset = PresetId::parse_str(val);
        }
        i += 1;
    }
    opts
}

fn main() {
    let opts = parse_cli();

    if opts.elevated_stop_stock {
        let _ = dxcore::stop_process_by_name("3DxVirtualLCD.exe");
        return;
    }
    if opts.elevated_install_logon_task {
        let _ = dxcore::stop_process_by_name("3DxVirtualLCD.exe");
        if let Err(e) = dxcore::install_elevated_logon_task() {
            let log_path = dxcore::dark_mode_dir().join("hud.log");
            let _ = fs::write(&log_path, format!("install_elevated_logon_task failed: {e}\r\n"));
            std::process::exit(1);
        }
        return;
    }
    if opts.elevated_remove_logon_task {
        if let Err(e) = dxcore::remove_elevated_logon_task() {
            let log_path = dxcore::dark_mode_dir().join("hud.log");
            let _ = fs::write(&log_path, format!("remove_elevated_logon_task failed: {e}\r\n"));
            std::process::exit(1);
        }
        return;
    }
    if opts.elevated_boot_guard {
        // Watch for up to 45s after Windows logon because 3DxService spawns 3DxVirtualLCD asynchronously
        let mut saw_and_killed = false;
        let mut quiet_ticks_after_kill = 0u32;
        for _ in 0..30 {
            match dxcore::stop_process_by_name("3DxVirtualLCD.exe") {
                dxcore::StopResult::Stopped => {
                    saw_and_killed = true;
                    quiet_ticks_after_kill = 0;
                }
                _ => {
                    if saw_and_killed {
                        quiet_ticks_after_kill += 1;
                        if quiet_ticks_after_kill >= 4 {
                            break;
                        }
                    }
                }
            }
            thread::sleep(Duration::from_millis(1500));
        }
        return;
    }
    if opts.restore_stock {
        let _ = dxcore::set_startup_enabled(false);
        let core = dxcore::find_3dx_win_core();
        let _ = dxcore::restart_stock_lcd(core.as_deref());
        return;
    }

    let mut state = theme::load_or_init_state();
    let mut cli_updated_theme = false;
    if opts.next {
        let next = state.active_preset.next_builtin();
        state.active_preset = next;
        state.active_custom_name = None;
        state.theme = ThemeConfig::from_preset(next);
        cli_updated_theme = true;
    } else if let Some(preset) = opts.preset {
        state.active_preset = preset;
        state.active_custom_name = None;
        state.theme = ThemeConfig::from_preset(preset);
        cli_updated_theme = true;
    }
    if cli_updated_theme {
        let _ = theme::save_state(&state);
    }

    // Single instance guard
    let mutex_w = dxcore::to_wide_null(OsStr::new(MUTEX_NAME));
    let (mutex_handle, already_running) = unsafe {
        let h = CreateMutexW(None, true, PCWSTR(mutex_w.as_ptr())).unwrap_or_default();
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        (h, exists)
    };

    if already_running {
        if cli_updated_theme {
            signal_named_event(RELOAD_EVENT_NAME);
        } else if !opts.minimized || opts.show {
            signal_named_event(SHOW_EVENT_NAME);
        }
        unsafe {
            let _ = CloseHandle(mutex_handle);
        }
        return;
    }

    let first_run_notice = run_first_launch_setup(&mut state);
    let worker = WorkerHandle::start(state.theme.clone(), state.compress_tiff);

    let shared_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let (menu_tx, menu_rx) = mpsc::channel::<tray_icon::menu::MenuId>();
    let (tray_tx, tray_rx) = mpsc::channel::<TrayAction>();
    let (ipc_tx, ipc_rx) = mpsc::channel::<IpcCommand>();

    let tray = TrayController::new(state.active_preset, state.theme.tray_accent).ok();

    let tray_ctx_menu = Arc::clone(&shared_ctx);
    MenuEvent::set_event_handler(Some(Arc::new(move |ev: tray_icon::menu::MenuEvent| {
        let _ = menu_tx.send(ev.id);
        if let Ok(g) = tray_ctx_menu.lock()
            && let Some(ctx) = g.as_ref()
        {
            ctx.request_repaint();
        }
    })));

    // Keep clean polling/wakeup on tray clicks & Windows named events
    let show_tx = ipc_tx.clone();
    let show_ctx = Arc::clone(&shared_ctx);
    thread::Builder::new()
        .name("ipc-event-listener".to_string())
        .spawn(move || {
            listen_named_events(show_tx, show_ctx);
        })
        .ok();

    let click_ctx = Arc::clone(&shared_ctx);
    let click_tx = tray_tx.clone();
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        let open = matches!(
            ev,
            TrayIconEvent::DoubleClick { .. }
                | TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
        );
        if open {
            let _ = click_tx.send(TrayAction::ShowWindow);
            if let Ok(g) = click_ctx.lock()
                && let Some(ctx) = g.as_ref()
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
        }
    }));

    let _ = &tray_tx;

    let window_icon = Arc::new(egui::IconData {
        rgba: tray::build_badge_rgba(state.theme.tray_accent),
        width: 32,
        height: 32,
    });

    let native_opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SME Orbital HUD")
            .with_inner_size([980.0, 636.0])
            .with_min_inner_size([840.0, 540.0])
            .with_icon(window_icon)
            .with_visible(!opts.minimized),
        ..Default::default()
    };

    let start_minimized = opts.minimized;
    let ctx_clone = Arc::clone(&shared_ctx);

    let res = eframe::run_native(
        "SME Orbital HUD",
        native_opts,
        Box::new(move |cc| {
            let app = SmeOrbitalApp::new(
                cc,
                state,
                worker,
                menu_rx,
                tray_rx,
                ipc_rx,
                tray,
                first_run_notice,
                start_minimized,
                ctx_clone,
            );
            Ok(Box::new(app))
        }),
    );

    if let Err(e) = res {
        let log_path = dxcore::dark_mode_dir().join("hud.log");
        let _ = fs::write(&log_path, format!("eframe::run_native error: {e}\r\n"));
        eprintln!("eframe::run_native error: {e}");
    }

    unsafe {
        let _ = CloseHandle(mutex_handle);
    }
}

fn run_first_launch_setup(state: &mut AppState) -> Option<String> {
    let dir = dxcore::dark_mode_dir();
    let _ = fs::create_dir_all(&dir);
    let _ = fs::create_dir_all(theme::themes_dir_path());

    // Stop legacy C# daemon if migrating from v1
    let _ = dxcore::stop_process_by_name("SpaceMouseDarkMode.exe");
    dxcore::remove_legacy_startup_shortcut();

    let _ = dxcore::disable_stock_animations();

    let mut notice: Option<String> = None;
    if !state.first_run_completed {
        if !state.startup_enabled && dxcore::set_startup_enabled(true).is_ok() {
            state.startup_enabled = true;
        }
        if dxcore::stop_process_by_name("3DxVirtualLCD.exe") == StopResult::NeedsElevation {
            notice = Some(
                "3DxVirtualLCD.exe is running with UIAccess privileges; click 'Stop Stock LCD Now (UAC)' to stop it for zero-flash rendering."
                    .to_string(),
            );
        }
        state.first_run_completed = true;
        let _ = theme::save_state(state);
    } else if dxcore::stop_process_by_name("3DxVirtualLCD.exe") == StopResult::NeedsElevation {
        notice = Some(
            "Stock 3DxVirtualLCD.exe is currently running with UIAccess privileges."
                .to_string(),
        );
    }
    notice
}

fn signal_named_event(name: &str) {
    let name_w = dxcore::to_wide_null(OsStr::new(name));
    unsafe {
        if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name_w.as_ptr())) {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        }
    }
}

fn listen_named_events(tx: mpsc::Sender<IpcCommand>, shared_ctx: Arc<Mutex<Option<egui::Context>>>) {
    let show_w = dxcore::to_wide_null(OsStr::new(SHOW_EVENT_NAME));
    let reload_w = dxcore::to_wide_null(OsStr::new(RELOAD_EVENT_NAME));
    unsafe {
        let Ok(h_show) = CreateEventW(None, false, false, PCWSTR(show_w.as_ptr())) else {
            return;
        };
        let Ok(h_reload) = CreateEventW(None, false, false, PCWSTR(reload_w.as_ptr())) else {
            let _ = CloseHandle(h_show);
            return;
        };
        let handles: [HANDLE; 2] = [h_show, h_reload];
        loop {
            let res = WaitForMultipleObjects(&handles, false, INFINITE);
            if res == WAIT_OBJECT_0 {
                let _ = tx.send(IpcCommand::ShowWindow);
                if let Ok(g) = shared_ctx.lock()
                    && let Some(ctx) = g.as_ref()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                }
            } else if res.0 == WAIT_OBJECT_0.0 + 1 {
                let _ = tx.send(IpcCommand::ReloadStateFromDisk);
                if let Ok(g) = shared_ctx.lock()
                    && let Some(ctx) = g.as_ref()
                {
                    ctx.request_repaint();
                }
            } else {
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}
