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
use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use eframe::egui;
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, OpenMutexW,
    SYNCHRONIZATION_ACCESS_RIGHTS, SetEvent, WaitForMultipleObjects,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT,
};
use windows::core::PCWSTR;

use crate::app::{IpcCommand, SmeOrbitalApp};
use crate::dxcore::StopResult;
use crate::theme::{AppState, PresetId, ThemeConfig};
use crate::tray::{TrayAction, TrayController};
use crate::worker::{WorkerCommand, WorkerHandle};

const DAEMON_MUTEX_NAME: &str = r"Local\SmeOrbitalHud";
const EDITOR_MUTEX_NAME: &str = r"Local\SmeOrbitalHudEditor";

const SHOW_EVENT_NAME: &str = r"Local\SmeOrbitalHudShow";
const RELOAD_EVENT_NAME: &str = r"Local\SmeOrbitalHudReload";
const PAUSE_EVENT_NAME: &str = r"Local\SmeOrbitalHudPause";
const RESUME_EVENT_NAME: &str = r"Local\SmeOrbitalHudResume";
const QUIT_EVENT_NAME: &str = r"Local\SmeOrbitalHudQuit";

const EDITOR_FOCUS_EVENT_NAME: &str = r"Local\SmeOrbitalHudEditorFocus";
const EDITOR_RELOAD_EVENT_NAME: &str = r"Local\SmeOrbitalHudEditorReload";
const EDITOR_QUIT_EVENT_NAME: &str = r"Local\SmeOrbitalHudEditorQuit";

struct CliOptions {
    minimized: bool,
    editor: bool,
    show: bool,
    preset: Option<PresetId>,
    next: bool,
    restore_stock: bool,
    elevated_stop_stock: bool,
    elevated_disable_stock: bool,
    elevated_restore_stock: bool,
    elevated_install_logon_task: bool,
    elevated_remove_logon_task: bool,
    elevated_boot_guard: bool,
}

fn parse_cli() -> CliOptions {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = CliOptions {
        minimized: false,
        editor: false,
        show: false,
        preset: None,
        next: false,
        restore_stock: false,
        elevated_stop_stock: false,
        elevated_disable_stock: false,
        elevated_restore_stock: false,
        elevated_install_logon_task: false,
        elevated_remove_logon_task: false,
        elevated_boot_guard: false,
    };

    let mut i = 0;
    while i < args.len() {
        let a = args[i].trim();
        if a.eq_ignore_ascii_case("--minimized") || a.eq_ignore_ascii_case("--tray") {
            opts.minimized = true;
        } else if a.eq_ignore_ascii_case("--editor") {
            opts.editor = true;
        } else if a.eq_ignore_ascii_case("--show") {
            opts.show = true;
        } else if a.eq_ignore_ascii_case("--next") {
            opts.next = true;
        } else if a.eq_ignore_ascii_case("--restore-stock") {
            opts.restore_stock = true;
        } else if a.eq_ignore_ascii_case("--elevated-stop-stock") {
            opts.elevated_stop_stock = true;
        } else if a.eq_ignore_ascii_case("--elevated-disable-stock") {
            opts.elevated_disable_stock = true;
        } else if a.eq_ignore_ascii_case("--elevated-restore-stock") {
            opts.elevated_restore_stock = true;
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

pub fn signal_daemon_reload() {
    signal_named_event(RELOAD_EVENT_NAME);
}

pub fn signal_daemon_pause() {
    signal_named_event(PAUSE_EVENT_NAME);
}

pub fn signal_daemon_resume() {
    signal_named_event(RESUME_EVENT_NAME);
}

pub fn signal_daemon_quit() {
    signal_named_event(QUIT_EVENT_NAME);
}

fn main() {
    let opts = parse_cli();

    if opts.elevated_stop_stock {
        let _ = dxcore::stop_process_by_name("3DxVirtualLCD.exe");
        return;
    }
    if opts.elevated_disable_stock {
        if let Err(e) = dxcore::disable_stock_lcd_elevated_body() {
            let log_path = dxcore::dark_mode_dir().join("hud.log");
            let _ = fs::write(
                &log_path,
                format!("disable_stock_lcd failed: {e}\r\n"),
            );
            std::process::exit(1);
        }
        return;
    }
    if opts.elevated_restore_stock {
        if let Err(e) = dxcore::restore_stock_lcd_file_elevated_body() {
            let log_path = dxcore::dark_mode_dir().join("hud.log");
            let _ = fs::write(
                &log_path,
                format!("restore_stock_lcd_file failed: {e}\r\n"),
            );
            std::process::exit(1);
        }
        return;
    }
    if opts.elevated_install_logon_task {
        let _ = dxcore::stop_process_by_name("3DxVirtualLCD.exe");
        if let Err(e) = dxcore::install_elevated_logon_task() {
            let log_path = dxcore::dark_mode_dir().join("hud.log");
            let _ = fs::write(
                &log_path,
                format!("install_elevated_logon_task failed: {e}\r\n"),
            );
            std::process::exit(1);
        }
        return;
    }
    if opts.elevated_remove_logon_task {
        if let Err(e) = dxcore::remove_elevated_logon_task() {
            let log_path = dxcore::dark_mode_dir().join("hud.log");
            let _ = fs::write(
                &log_path,
                format!("remove_elevated_logon_task failed: {e}\r\n"),
            );
            std::process::exit(1);
        }
        return;
    }
    if opts.elevated_boot_guard {
        let mut saw_and_killed = false;
        let mut quiet_ticks_after_kill = 0u32;
        for _ in 0..30 {
            match dxcore::stop_process_by_name("3DxVirtualLCD.exe") {
                StopResult::Stopped => {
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

    if opts.minimized {
        run_tray_daemon(state, cli_updated_theme);
        return;
    }

    if opts.editor {
        ensure_daemon_running(&mut state);
        run_editor_window(state);
        return;
    }

    // Standard launch (no flags or --show):
    if is_mutex_active(DAEMON_MUTEX_NAME) {
        if cli_updated_theme {
            signal_named_event(RELOAD_EVENT_NAME);
            signal_named_event(EDITOR_RELOAD_EVENT_NAME);
        }
        if !cli_updated_theme || opts.show {
            signal_named_event(SHOW_EVENT_NAME);
        }
        return;
    }

    // Cold launch: initialize first-run setup, start pure-Win32 daemon in tray, and open Editor here.
    let notice = run_first_launch_setup(&mut state);
    spawn_self_flag("--minimized");
    thread::sleep(Duration::from_millis(120));
    run_editor_window_with_notice(state, notice);
}

fn ensure_daemon_running(state: &mut AppState) {
    if !is_mutex_active(DAEMON_MUTEX_NAME) {
        let _ = run_first_launch_setup(state);
        spawn_self_flag("--minimized");
        thread::sleep(Duration::from_millis(120));
    }
}

fn run_tray_daemon(mut state: AppState, cli_updated_theme: bool) {
    let (mutex_handle, already_running) = acquire_mutex(DAEMON_MUTEX_NAME);
    if already_running {
        if cli_updated_theme {
            signal_named_event(RELOAD_EVENT_NAME);
        }
        close_handle(mutex_handle);
        return;
    }

    let _ = run_first_launch_setup(&mut state);
    let mut worker = WorkerHandle::start(state.theme.clone(), true);
    let mut tray = match TrayController::new(state.active_preset, state.theme.tray_accent) {
        Ok(t) => Some(t),
        Err(e) => {
            let log_path = dxcore::dark_mode_dir().join("hud.log");
            let _ = fs::write(&log_path, format!("TrayController::new failed: {e}\r\n"));
            None
        }
    };

    let (menu_tx, menu_rx) = mpsc::channel::<tray_icon::menu::MenuId>();
    let (tray_tx, tray_rx) = mpsc::channel::<TrayAction>();

    let h_show = create_auto_event(Some(SHOW_EVENT_NAME));
    let h_reload = create_auto_event(Some(RELOAD_EVENT_NAME));
    let h_pause = create_auto_event(Some(PAUSE_EVENT_NAME));
    let h_resume = create_auto_event(Some(RESUME_EVENT_NAME));
    let h_quit = create_auto_event(Some(QUIT_EVENT_NAME));
    let h_tray_wake = create_auto_event(None);

    let wake_menu = h_tray_wake.0 as usize;
    MenuEvent::set_event_handler(Some(Arc::new(move |ev: tray_icon::menu::MenuEvent| {
        let _ = menu_tx.send(ev.id);
        unsafe {
            let _ = SetEvent(HANDLE(wake_menu as *mut _));
        }
    })));

    let wake_click = h_tray_wake.0 as usize;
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
            unsafe {
                let _ = SetEvent(HANDLE(wake_click as *mut _));
            }
        }
    }));

    let handles = [
        h_show,
        h_reload,
        h_pause,
        h_resume,
        h_quit,
        h_tray_wake,
    ];

    loop {
        if !pump_win32_messages() {
            break;
        }

        // Handle tray actions
        let mut actions = Vec::new();
        while let Ok(id) = menu_rx.try_recv() {
            if let Some(t) = &tray
                && let Some(act) = t.action_for_menu_id(&id)
            {
                actions.push(act);
            }
        }
        while let Ok(act) = tray_rx.try_recv() {
            actions.push(act);
        }

        let mut should_quit = false;
        for act in actions {
            match act {
                TrayAction::ShowWindow => open_or_focus_editor(),
                TrayAction::SelectPreset(p) => {
                    if p == PresetId::Custom {
                        let custom = theme::list_custom_themes();
                        if let Some(first) = custom.first() {
                            state.active_preset = PresetId::Custom;
                            state.active_custom_name = Some(first.name.clone());
                            state.theme = first.theme.clone();
                        }
                    } else {
                        state.active_preset = p;
                        state.active_custom_name = None;
                        state.theme = ThemeConfig::from_preset(p);
                    }
                    let _ = theme::save_state(&state);
                    worker.send(WorkerCommand::UpdateTheme(state.theme.clone()));
                    if let Some(t) = &mut tray {
                        t.sync_theme(state.active_preset, state.theme.tray_accent);
                    }
                    signal_named_event(EDITOR_RELOAD_EVENT_NAME);
                }
                TrayAction::CycleNext => {
                    let next = state.active_preset.next_builtin();
                    state.active_preset = next;
                    state.active_custom_name = None;
                    state.theme = ThemeConfig::from_preset(next);
                    let _ = theme::save_state(&state);
                    worker.send(WorkerCommand::UpdateTheme(state.theme.clone()));
                    if let Some(t) = &mut tray {
                        t.sync_theme(state.active_preset, state.theme.tray_accent);
                    }
                    signal_named_event(EDITOR_RELOAD_EVENT_NAME);
                }
                TrayAction::Quit => {
                    should_quit = true;
                }
            }
        }
        if should_quit {
            signal_named_event(EDITOR_QUIT_EVENT_NAME);
            break;
        }

        let valid_handles: Vec<HANDLE> = handles.iter().copied().filter(|h| !h.is_invalid()).collect();
        if valid_handles.is_empty() {
            thread::sleep(Duration::from_millis(100));
            continue;
        }

        let res = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&valid_handles),
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };

        if !pump_win32_messages() {
            break;
        }

        let idx = res.0.wrapping_sub(WAIT_OBJECT_0.0);
        if (idx as usize) < valid_handles.len() {
            let triggered = valid_handles[idx as usize];
            if triggered == h_show {
                open_or_focus_editor();
            } else if triggered == h_reload {
                let reloaded = theme::load_or_init_state();
                state = reloaded;
                worker.send(WorkerCommand::UpdateTheme(state.theme.clone()));
                if let Some(t) = &mut tray {
                    t.sync_theme(state.active_preset, state.theme.tray_accent);
                }
                signal_named_event(EDITOR_RELOAD_EVENT_NAME);
            } else if triggered == h_pause {
                worker.send(WorkerCommand::SetPaused(true));
            } else if triggered == h_resume {
                worker.send(WorkerCommand::SetPaused(false));
            } else if triggered == h_quit {
                break;
            }
        }
    }

    worker.shutdown();
    for h in handles {
        close_handle(h);
    }
    close_handle(mutex_handle);
}

fn pump_win32_messages() -> bool {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

fn open_or_focus_editor() {
    if is_mutex_active(EDITOR_MUTEX_NAME) {
        signal_named_event(EDITOR_FOCUS_EVENT_NAME);
    } else {
        spawn_self_flag("--editor");
    }
}

fn run_editor_window(state: AppState) {
    run_editor_window_with_notice(state, None);
}

fn run_editor_window_with_notice(state: AppState, first_run_notice: Option<String>) {
    let (mutex_handle, already_running) = acquire_mutex(EDITOR_MUTEX_NAME);
    if already_running {
        signal_named_event(EDITOR_FOCUS_EVENT_NAME);
        close_handle(mutex_handle);
        return;
    }

    let worker = WorkerHandle::start(state.theme.clone(), false);
    let shared_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let (ipc_tx, ipc_rx) = mpsc::channel::<IpcCommand>();

    let show_ctx = Arc::clone(&shared_ctx);
    thread::Builder::new()
        .name("editor-ipc-listener".to_string())
        .spawn(move || {
            listen_editor_events(ipc_tx, show_ctx);
        })
        .ok();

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
            .with_icon(window_icon),
        ..Default::default()
    };

    let ctx_clone = Arc::clone(&shared_ctx);
    let res = eframe::run_native(
        "SME Orbital HUD",
        native_opts,
        Box::new(move |cc| {
            let app = SmeOrbitalApp::new(cc, state, worker, ipc_rx, first_run_notice, ctx_clone);
            Ok(Box::new(app))
        }),
    );

    if let Err(e) = res {
        let log_path = dxcore::dark_mode_dir().join("hud.log");
        let _ = fs::write(&log_path, format!("eframe::run_native error: {e}\r\n"));
        eprintln!("eframe::run_native error: {e}");
    }

    close_handle(mutex_handle);
}

fn spawn_self_flag(flag: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg(flag).spawn();
    }
}

fn acquire_mutex(name: &str) -> (HANDLE, bool) {
    let w = dxcore::to_wide_null(OsStr::new(name));
    unsafe {
        let h = CreateMutexW(None, true, PCWSTR(w.as_ptr())).unwrap_or_default();
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        (h, exists)
    }
}

fn is_mutex_active(name: &str) -> bool {
    let w = dxcore::to_wide_null(OsStr::new(name));
    unsafe {
        if let Ok(h) = OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, PCWSTR(w.as_ptr())) {
            let _ = CloseHandle(h);
            true
        } else {
            false
        }
    }
}

fn create_auto_event(name: Option<&str>) -> HANDLE {
    unsafe {
        match name {
            Some(n) => {
                let w = dxcore::to_wide_null(OsStr::new(n));
                CreateEventW(None, false, false, PCWSTR(w.as_ptr())).unwrap_or_default()
            }
            None => CreateEventW(None, false, false, PCWSTR::null()).unwrap_or_default(),
        }
    }
}

fn close_handle(h: HANDLE) {
    if !h.is_invalid() {
        unsafe {
            let _ = CloseHandle(h);
        }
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
                "3DxVirtualLCD.exe is running with UIAccess privileges; click 'Stop Now (UAC)' to stop it for zero-flash rendering."
                    .to_string(),
            );
        }
        state.first_run_completed = true;
        let _ = theme::save_state(state);
    } else if dxcore::stop_process_by_name("3DxVirtualLCD.exe") == StopResult::NeedsElevation {
        notice = Some(
            "Stock 3DxVirtualLCD.exe is currently running with UIAccess privileges.".to_string(),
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

fn listen_editor_events(
    tx: mpsc::Sender<IpcCommand>,
    shared_ctx: Arc<Mutex<Option<egui::Context>>>,
) {
    let h_focus = create_auto_event(Some(EDITOR_FOCUS_EVENT_NAME));
    let h_reload = create_auto_event(Some(EDITOR_RELOAD_EVENT_NAME));
    let h_quit = create_auto_event(Some(EDITOR_QUIT_EVENT_NAME));
    if h_focus.is_invalid() || h_reload.is_invalid() || h_quit.is_invalid() {
        close_handle(h_focus);
        close_handle(h_reload);
        close_handle(h_quit);
        return;
    }

    let handles = [h_focus, h_reload, h_quit];
    loop {
        let res = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if res == WAIT_OBJECT_0 {
            let _ = tx.send(IpcCommand::FocusWindow);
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
        } else if res.0 == WAIT_OBJECT_0.0 + 2 {
            let _ = tx.send(IpcCommand::QuitApp);
            if let Ok(g) = shared_ctx.lock()
                && let Some(ctx) = g.as_ref()
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx.request_repaint();
            }
            break;
        } else {
            thread::sleep(Duration::from_millis(100));
        }
    }

    for h in handles {
        close_handle(h);
    }
}
