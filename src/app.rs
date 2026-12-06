use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle, TextureHandle,
    TextureOptions, Vec2,
};

use crate::dxcore::{self, StopResult};
use crate::renderer::{HUD_HEIGHT, HUD_WIDTH, LEFT_KEYS, RIGHT_KEYS};
use crate::theme::{
    self, AppState, DeckStyle, FilterStyle, HeaderFont, NamedThemeFile, PresetId, RgbaColor,
    ThemeConfig,
};
use crate::tray::{TrayAction, TrayController};
use crate::worker::{WorkerCommand, WorkerHandle, WorkerSnapshot};

/// Workstation design tokens: matte anodized obsidian, warm titanium ink, signal copper-amber.
mod tokens {
    use eframe::egui::{Color32, CornerRadius};

    pub const BG_CANVAS: Color32 = Color32::from_rgb(18, 17, 16);
    pub const BG_RAIL: Color32 = Color32::from_rgb(23, 22, 21);
    pub const BG_WELL: Color32 = Color32::from_rgb(26, 24, 23);
    pub const BG_SURFACE: Color32 = Color32::from_rgb(33, 30, 28);
    pub const BG_SURFACE_HOVER: Color32 = Color32::from_rgb(43, 39, 36);
    pub const BG_SURFACE_ACTIVE: Color32 = Color32::from_rgb(40, 33, 27);
    pub const BG_BEZEL: Color32 = Color32::from_rgb(11, 10, 10);

    pub const HAIRLINE: Color32 = Color32::from_rgb(48, 44, 41);
    pub const HAIRLINE_STRONG: Color32 = Color32::from_rgb(72, 66, 60);

    pub const INK_PRIMARY: Color32 = Color32::from_rgb(237, 233, 226);
    pub const INK_SECONDARY: Color32 = Color32::from_rgb(164, 157, 148);
    pub const INK_MUTED: Color32 = Color32::from_rgb(115, 110, 103);

    pub const ACCENT: Color32 = Color32::from_rgb(217, 122, 43);
    pub const ACCENT_FILL: Color32 = Color32::from_rgb(196, 106, 36);
    pub const ACCENT_INK: Color32 = Color32::from_rgb(248, 244, 238);

    pub const STATUS_OK: Color32 = Color32::from_rgb(84, 178, 128);
    pub const STATUS_WARN: Color32 = Color32::from_rgb(224, 164, 62);
    pub const NOTICE_BG: Color32 = Color32::from_rgb(38, 30, 21);
    pub const NOTICE_STROKE: Color32 = Color32::from_rgb(142, 102, 46);
    pub const PAUSED_BG: Color32 = Color32::from_rgb(25, 31, 37);
    pub const PAUSED_STROKE: Color32 = Color32::from_rgb(76, 102, 128);

    pub const RAIL_WIDTH: f32 = 236.0;
    pub const SPACE_SM: f32 = 8.0;
    pub const SPACE_MD: f32 = 14.0;
    pub const SPACE_LG: f32 = 20.0;

    pub const RADIUS_FRAME: CornerRadius = CornerRadius::same(5);
    pub const RADIUS_CONTROL: CornerRadius = CornerRadius::same(4);
    pub const RADIUS_BEZEL: CornerRadius = CornerRadius::same(7);
}

#[derive(Debug, Clone)]
pub enum IpcCommand {
    ShowWindow,
    ReloadStateFromDisk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorTab {
    QuickTune,
    AllColors,
    System,
}

pub struct SmeOrbitalApp {
    state: AppState,
    custom_themes: Vec<NamedThemeFile>,
    worker: WorkerHandle,
    tray: Option<TrayController>,
    menu_rx: mpsc::Receiver<tray_icon::menu::MenuId>,
    tray_rx: mpsc::Receiver<TrayAction>,
    ipc_rx: mpsc::Receiver<IpcCommand>,

    preview_tex: Option<TextureHandle>,
    last_frame_seq: u64,

    simulated_key: Option<String>,
    preview_scale_x125: bool,
    save_theme_name: String,
    active_tab: EditorTab,

    core_dir: Option<PathBuf>,
    stock_lcd_running: bool,
    logon_task_installed: bool,
    last_sys_poll: Instant,

    status_message: Option<(String, bool)>,
    first_run_notice: Option<String>,
    hidden_on_start: bool,
    applied_initial_hide: bool,
    quitting: bool,
}

impl SmeOrbitalApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial_state: AppState,
        worker: WorkerHandle,
        menu_rx: mpsc::Receiver<tray_icon::menu::MenuId>,
        tray_rx: mpsc::Receiver<TrayAction>,
        ipc_rx: mpsc::Receiver<IpcCommand>,
        tray: Option<TrayController>,
        first_run_notice: Option<String>,
        start_minimized: bool,
        shared_egui_ctx: Arc<Mutex<Option<egui::Context>>>,
    ) -> Self {
        apply_app_fonts(&cc.egui_ctx);
        apply_app_visuals(&cc.egui_ctx);
        worker.set_repaint_ctx(cc.egui_ctx.clone());
        if let Ok(mut g) = shared_egui_ctx.lock() {
            *g = Some(cc.egui_ctx.clone());
        }

        let core_dir = dxcore::find_3dx_win_core();
        let stock_lcd_running = dxcore::is_process_running("3DxVirtualLCD.exe");
        let logon_task_installed = dxcore::is_logon_task_installed();

        Self {
            state: initial_state,
            custom_themes: theme::list_custom_themes(),
            worker,
            tray,
            menu_rx,
            tray_rx,
            ipc_rx,
            preview_tex: None,
            last_frame_seq: 0,
            simulated_key: None,
            preview_scale_x125: false,
            save_theme_name: "My Custom Theme".to_string(),
            active_tab: EditorTab::QuickTune,
            core_dir,
            stock_lcd_running,
            logon_task_installed,
            last_sys_poll: Instant::now(),
            status_message: None,
            first_run_notice,
            hidden_on_start: start_minimized,
            applied_initial_hide: false,
            quitting: false,
        }
    }

    fn apply_theme_change(&mut self, mark_custom_if_edited: bool) {
        if mark_custom_if_edited && self.state.active_preset != PresetId::Custom {
            self.state.active_preset = PresetId::Custom;
        }
        self.worker
            .send(WorkerCommand::UpdateTheme(self.state.theme.clone()));
        if let Err(e) = theme::save_state(&self.state) {
            self.status_message = Some((format!("Save failed: {e}"), true));
        }
        if let Some(tray) = &mut self.tray {
            tray.sync_theme(self.state.active_preset, self.state.theme.tray_accent);
        }
    }

    fn select_builtin_preset(&mut self, preset: PresetId) {
        self.state.active_preset = preset;
        self.state.active_custom_name = None;
        self.state.theme = ThemeConfig::from_preset(preset);
        self.apply_theme_change(false);
        self.status_message = Some((format!("Active preset: {}", preset.display_name()), false));
    }

    fn select_custom_theme(&mut self, named: &NamedThemeFile) {
        self.state.active_preset = PresetId::Custom;
        self.state.active_custom_name = Some(named.name.clone());
        self.state.theme = named.theme.clone();
        self.apply_theme_change(false);
        self.status_message = Some((format!("Loaded custom theme: {}", named.name), false));
    }

    fn toggle_simulated_key(&mut self, key: &str) {
        if self.simulated_key.as_deref() == Some(key) {
            self.simulated_key = None;
        } else {
            self.simulated_key = Some(key.to_string());
        }
        self.worker
            .send(WorkerCommand::SetSimulatedPress(self.simulated_key.clone()));
    }

    fn handle_import_theme(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Theme files", &["toml", "ini"])
            .pick_file()
        {
            match theme::import_theme_file(&path) {
                Ok(named) => {
                    let _ = theme::save_custom_theme(&named.name, named.base_preset, &named.theme);
                    self.custom_themes = theme::list_custom_themes();
                    self.select_custom_theme(&named);
                }
                Err(e) => self.status_message = Some((e, true)),
            }
        }
    }

    fn handle_export_theme(&mut self) {
        let default_name = format!("{}.toml", self.state.active_preset.id());
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("TOML theme", &["toml"])
            .save_file()
        {
            let title = self.active_theme_label();
            match theme::export_theme_file(&path, &title, &self.state.theme) {
                Ok(()) => {
                    self.status_message =
                        Some((format!("Exported to {}", path.display()), false));
                }
                Err(e) => self.status_message = Some((e, true)),
            }
        }
    }

    fn handle_restore_preset_defaults(&mut self) {
        let base = if self.state.active_preset == PresetId::Custom {
            PresetId::Studio
        } else {
            self.state.active_preset
        };
        self.select_builtin_preset(base);
        self.status_message = Some((format!("Restored {} defaults", base.display_name()), false));
    }

    fn handle_restore_factory_studio(&mut self) {
        self.state.active_preset = PresetId::Studio;
        self.state.active_custom_name = None;
        self.state.theme = ThemeConfig::from_preset(PresetId::Studio);
        self.apply_theme_change(false);
        self.status_message = Some(("Reset theme to Studio Pro default".to_string(), false));
    }

    fn handle_restore_stock_lcd(&mut self) {
        self.worker.send(WorkerCommand::SetPaused(true));
        if self.logon_task_installed {
            let _ = dxcore::run_self_elevated("--elevated-remove-logon-task");
            self.logon_task_installed = dxcore::is_logon_task_installed();
        }
        let _ = dxcore::set_startup_enabled(false);
        self.state.startup_enabled = false;
        let _ = theme::save_state(&self.state);

        match dxcore::restart_stock_lcd(self.core_dir.as_deref()) {
            Ok(()) => {
                self.stock_lcd_running = true;
                self.status_message = Some((
                    "Stock 3DxVirtualLCD.exe restarted and startup disabled. Click 'Resume Dark HUD' anytime to switch back."
                        .to_string(),
                    false,
                ));
            }
            Err(e) => {
                self.status_message = Some((e, true));
            }
        }
    }

    fn handle_install_logon_task(&mut self) {
        match dxcore::run_self_elevated("--elevated-install-logon-task") {
            Ok(true) => {
                self.logon_task_installed = dxcore::is_logon_task_installed();
                self.stock_lcd_running = dxcore::is_process_running("3DxVirtualLCD.exe");
                if !self.stock_lcd_running {
                    self.first_run_notice = None;
                    self.worker.send(WorkerCommand::SetPaused(false));
                }
                if self.logon_task_installed {
                    self.status_message = Some((
                        "Installed elevated logon task and stopped stock 3DxVirtualLCD.exe."
                            .to_string(),
                        false,
                    ));
                } else {
                    self.status_message = Some((
                        "UAC finished, but SMEOrbitalHudStopStockLCD task was not registered. Check hud.log."
                            .to_string(),
                        true,
                    ));
                }
            }
            Ok(false) => {
                self.status_message = Some(("UAC prompt was cancelled.".to_string(), true));
            }
            Err(e) => {
                self.status_message = Some((e, true));
            }
        }
    }

    fn handle_remove_logon_task(&mut self) {
        match dxcore::run_self_elevated("--elevated-remove-logon-task") {
            Ok(true) => {
                self.logon_task_installed = dxcore::is_logon_task_installed();
                self.status_message = Some(("Removed elevated logon task.".to_string(), false));
            }
            Ok(false) => {
                self.status_message = Some(("UAC prompt was cancelled.".to_string(), true));
            }
            Err(e) => {
                self.status_message = Some((e, true));
            }
        }
    }

    fn handle_stop_stock_lcd(&mut self) {
        match dxcore::stop_process_by_name("3DxVirtualLCD.exe") {
            StopResult::Stopped | StopResult::NotRunning => {
                self.stock_lcd_running = false;
                self.first_run_notice = None;
                self.worker.send(WorkerCommand::SetPaused(false));
                self.status_message =
                    Some(("Stock 3DxVirtualLCD.exe stopped cleanly.".to_string(), false));
            }
            StopResult::NeedsElevation => {
                match dxcore::run_self_elevated("--elevated-stop-stock") {
                    Ok(true) => {
                        self.stock_lcd_running = dxcore::is_process_running("3DxVirtualLCD.exe");
                        self.first_run_notice = None;
                        self.worker.send(WorkerCommand::SetPaused(false));
                        self.status_message = Some((
                            "Stock 3DxVirtualLCD.exe stopped via Administrator UAC.".to_string(),
                            false,
                        ));
                    }
                    Ok(false) => {
                        self.status_message = Some(("UAC prompt was cancelled.".to_string(), true));
                    }
                    Err(e) => {
                        self.status_message = Some((e, true));
                    }
                }
            }
            StopResult::Error(e) => {
                self.status_message = Some((e, true));
            }
        }
    }

    fn process_background_events(&mut self, ctx: &egui::Context) {
        let mut pending = Vec::new();
        while let Ok(id) = self.menu_rx.try_recv() {
            if let Some(tray) = &self.tray
                && let Some(act) = tray.action_for_menu_id(&id)
            {
                pending.push(act);
            }
        }
        while let Ok(act) = self.tray_rx.try_recv() {
            pending.push(act);
        }

        for act in pending {
            match act {
                TrayAction::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::SelectPreset(p) => {
                    if p == PresetId::Custom {
                        if let Some(first) = self.custom_themes.first().cloned() {
                            self.select_custom_theme(&first);
                        }
                    } else {
                        self.select_builtin_preset(p);
                    }
                }
                TrayAction::CycleNext => {
                    let next = self.state.active_preset.next_builtin();
                    self.select_builtin_preset(next);
                }
                TrayAction::Quit => {
                    self.quitting = true;
                    self.worker.shutdown();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        while let Ok(cmd) = self.ipc_rx.try_recv() {
            match cmd {
                IpcCommand::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                IpcCommand::ReloadStateFromDisk => {
                    let reloaded = theme::load_or_init_state();
                    self.state = reloaded;
                    self.custom_themes = theme::list_custom_themes();
                    self.worker
                        .send(WorkerCommand::UpdateTheme(self.state.theme.clone()));
                    if let Some(tray) = &mut self.tray {
                        tray.sync_theme(self.state.active_preset, self.state.theme.tray_accent);
                    }
                }
            }
        }
    }

    fn active_theme_label(&self) -> String {
        if self.state.active_preset == PresetId::Custom {
            self.state
                .active_custom_name
                .clone()
                .unwrap_or_else(|| "Custom Theme".to_string())
        } else {
            self.state.active_preset.display_name().to_string()
        }
    }

    fn active_theme_subtitle(&self) -> &'static str {
        if self.state.active_preset == PresetId::Custom && self.state.active_custom_name.is_none()
        {
            "Modified theme tokens (unsaved)"
        } else {
            self.state.active_preset.subtitle()
        }
    }
}

impl eframe::App for SmeOrbitalApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        if self.hidden_on_start && !self.applied_initial_hide {
            self.applied_initial_hide = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        self.process_background_events(ctx);

        if self.last_sys_poll.elapsed() >= Duration::from_secs(2) {
            self.stock_lcd_running = dxcore::is_process_running("3DxVirtualLCD.exe");
            self.logon_task_installed = dxcore::is_logon_task_installed();
            self.last_sys_poll = Instant::now();
        }

        let snap = self.worker.snapshot();
        if snap.frame_seq != self.last_frame_seq
            && snap.preview_rgba.len() == (HUD_WIDTH * HUD_HEIGHT * 4) as usize
        {
            let img = ColorImage::from_rgba_unmultiplied(
                [HUD_WIDTH as usize, HUD_HEIGHT as usize],
                &snap.preview_rgba,
            );
            match &mut self.preview_tex {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    self.preview_tex =
                        Some(ctx.load_texture("hud_preview", img, TextureOptions::LINEAR));
                }
            }
            self.last_frame_seq = snap.frame_seq;
        }

        self.render_left_rail(ui, &snap);
        self.render_main_pane(ui, ctx, &snap);
    }
}

impl SmeOrbitalApp {
    fn render_left_rail(&mut self, ui: &mut egui::Ui, snap: &WorkerSnapshot) {
        let rail_frame = egui::Frame::new()
            .fill(tokens::BG_RAIL)
            .inner_margin(Margin::symmetric(14, 16));

        egui::Panel::left("preset_rail")
            .exact_size(tokens::RAIL_WIDTH)
            .resizable(false)
            .frame(rail_frame)
            .show(ui, |ui| {
                // Brand emblem + title
                ui.horizontal(|ui| {
                    draw_device_mark(ui, tokens::ACCENT);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("SME Orbital HUD")
                                .size(14.5)
                                .strong()
                                .color(tokens::INK_PRIMARY),
                        );
                        ui.label(
                            RichText::new("SpaceMouse Enterprise")
                                .small()
                                .color(tokens::INK_MUTED),
                        );
                    });
                });

                ui.add_space(tokens::SPACE_MD);
                draw_hairline(ui, tokens::HAIRLINE);
                ui.add_space(tokens::SPACE_MD);

                // Bottom live telemetry footer pinned cleanly at rail base
                egui::Panel::bottom("rail_telemetry")
                    .frame(egui::Frame::new().fill(tokens::BG_RAIL))
                    .show(ui, |ui| {
                        draw_hairline(ui, tokens::HAIRLINE);
                        ui.add_space(tokens::SPACE_SM);
                        telemetry_kv(ui, "Profile", &snap.active_app, tokens::INK_PRIMARY);
                        telemetry_kv(
                            ui,
                            "Driver",
                            if snap.com_connected {
                                "COM live"
                            } else {
                                "Fallback"
                            },
                            if snap.com_connected {
                                tokens::STATUS_OK
                            } else {
                                tokens::STATUS_WARN
                            },
                        );
                        telemetry_kv(
                            ui,
                            "Stock LCD",
                            if self.stock_lcd_running {
                                "Running"
                            } else {
                                "Stopped"
                            },
                            if self.stock_lcd_running {
                                tokens::STATUS_WARN
                            } else {
                                tokens::STATUS_OK
                            },
                        );
                    });

                // Preset list + custom themes library
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Presets")
                                .size(12.5)
                                .strong()
                                .color(tokens::INK_SECONDARY),
                        );
                        ui.add_space(6.0);

                        for preset in PresetId::BUILTINS {
                            let selected = self.state.active_preset == preset;
                            let preview_cfg = ThemeConfig::from_preset(preset);
                            if draw_preset_row(ui, preset, &preview_cfg, selected) {
                                self.select_builtin_preset(preset);
                            }
                            ui.add_space(3.0);
                        }

                        ui.add_space(tokens::SPACE_MD);
                        draw_hairline(ui, tokens::HAIRLINE);
                        ui.add_space(tokens::SPACE_SM);

                        ui.label(
                            RichText::new("Custom library")
                                .size(12.5)
                                .strong()
                                .color(tokens::INK_SECONDARY),
                        );
                        ui.add_space(6.0);

                        // Save active style input + action
                        ui.horizontal(|ui| {
                            let input_w = (ui.available_width() - 56.0).max(80.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.save_theme_name)
                                    .desired_width(input_w)
                                    .hint_text("Theme name"),
                            );
                            let save_btn = egui::Button::new(
                                RichText::new("Save").small().color(tokens::ACCENT_INK),
                            )
                            .fill(tokens::ACCENT_FILL)
                            .stroke(Stroke::NONE)
                            .corner_radius(tokens::RADIUS_CONTROL)
                            .min_size(Vec2::new(48.0, 24.0));

                            if ui.add(save_btn).clicked() {
                                let name = self.save_theme_name.trim().to_string();
                                if !name.is_empty() {
                                    match theme::save_custom_theme(
                                        &name,
                                        Some(self.state.active_preset),
                                        &self.state.theme,
                                    ) {
                                        Ok(_) => {
                                            self.custom_themes = theme::list_custom_themes();
                                            self.state.active_preset = PresetId::Custom;
                                            self.state.active_custom_name = Some(name.clone());
                                            let _ = theme::save_state(&self.state);
                                            self.status_message = Some((
                                                format!("Saved custom theme '{name}'"),
                                                false,
                                            ));
                                        }
                                        Err(e) => self.status_message = Some((e, true)),
                                    }
                                }
                            }
                        });

                        ui.add_space(6.0);
                        if self.custom_themes.is_empty() {
                            ui.label(
                                RichText::new("No saved custom themes yet.")
                                    .small()
                                    .color(tokens::INK_MUTED),
                            );
                        } else {
                            let themes = self.custom_themes.clone();
                            for ct in themes {
                                let selected = self.state.active_preset == PresetId::Custom
                                    && self.state.active_custom_name.as_deref()
                                        == Some(ct.name.as_str());
                                ui.horizontal(|ui| {
                                    let row_w = (ui.available_width() - 26.0).max(80.0);
                                    let fill = if selected {
                                        tokens::BG_SURFACE_ACTIVE
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    let stroke = if selected {
                                        Stroke::new(1.0, tokens::ACCENT)
                                    } else {
                                        Stroke::NONE
                                    };
                                    let btn = egui::Button::new(
                                        RichText::new(&ct.name)
                                            .small()
                                            .color(if selected {
                                                tokens::INK_PRIMARY
                                            } else {
                                                tokens::INK_SECONDARY
                                            }),
                                    )
                                    .fill(fill)
                                    .stroke(stroke)
                                    .min_size(Vec2::new(row_w, 24.0));
                                    if ui.add(btn).clicked() {
                                        self.select_custom_theme(&ct);
                                    }
                                    if ui
                                        .small_button("×")
                                        .on_hover_text("Delete custom theme")
                                        .clicked()
                                    {
                                        let _ = theme::delete_custom_theme(&ct.name);
                                        self.custom_themes = theme::list_custom_themes();
                                    }
                                });
                            }
                        }
                    });
            });
    }

    fn render_main_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        snap: &WorkerSnapshot,
    ) {
        // Vertical 1px separator is automatic beside Panel::left only if drawn via Frame stroke or explicitly,
        // so paint clean 1px divider & generous studio padding inside CentralPanel.
        let status_footer = egui::Frame::new()
            .fill(tokens::BG_CANVAS)
            .inner_margin(Margin::symmetric(tokens::SPACE_LG as i8, 8));

        egui::Panel::bottom("main_status_footer")
            .frame(status_footer)
            .show(ui, |ui| {
                draw_hairline(ui, tokens::HAIRLINE);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if let Some((msg, is_warn)) = &self.status_message {
                        let col = if *is_warn {
                            tokens::STATUS_WARN
                        } else {
                            tokens::STATUS_OK
                        };
                        ui.label(RichText::new(msg).small().color(col));
                    } else if snap.last_tiff_bytes > 0 {
                        let mode = if self.state.compress_tiff {
                            "LZW"
                        } else {
                            "24-bpp raw"
                        };
                        let kb = snap.last_tiff_bytes as f32 / 1024.0;
                        ui.label(
                            RichText::new(format!(
                                "Output: sp3.lcdcfg.tiff ({kb:.1} KB, {mode})"
                            ))
                            .small()
                            .color(tokens::INK_MUTED),
                        );
                    } else {
                        ui.label(
                            RichText::new("Output target: sp3.lcdcfg.tiff (24-bpp TIFF)")
                                .small()
                                .color(tokens::INK_MUTED),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Frame #{}", snap.frame_seq))
                                .monospace()
                                .small()
                                .color(tokens::INK_MUTED),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(tokens::BG_CANVAS)
                    .inner_margin(Margin::symmetric(tokens::SPACE_LG as i8, 14)),
            )
            .show(ui, |ui| {
                // Studio Header Bar
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.active_theme_label())
                            .size(18.0)
                            .strong()
                            .color(tokens::INK_PRIMARY),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(self.active_theme_subtitle())
                            .size(12.5)
                            .color(tokens::INK_SECONDARY),
                    );

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        dropdown_menu(ui, "App", |ui| {
                            if ui.button("Open Config Folder").clicked() {
                                ui.close();
                                dxcore::open_folder_in_explorer(&dxcore::dark_mode_dir());
                            }
                            if ui.button("Minimize to Tray").clicked() {
                                ui.close();
                                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                            }
                            ui.separator();
                            if ui.button("Quit").clicked() {
                                ui.close();
                                self.quitting = true;
                                self.worker.shutdown();
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });

                        dropdown_menu(ui, "Restore", |ui| {
                            if ui.button("Restore Current Preset Defaults").clicked() {
                                ui.close();
                                self.handle_restore_preset_defaults();
                            }
                            if ui.button("Reset Theme to Studio Pro Default").clicked() {
                                ui.close();
                                self.handle_restore_factory_studio();
                            }
                            ui.separator();
                            if ui
                                .button("Restore Stock 3DxVirtualLCD & Revert Startup")
                                .on_hover_text(
                                    "Pauses dark HUD, restarts 3Dconnexion stock LCD, and removes auto-launch",
                                )
                                .clicked()
                            {
                                ui.close();
                                self.handle_restore_stock_lcd();
                            }
                        });

                        if ui.button("Export").clicked() {
                            self.handle_export_theme();
                        }
                        if ui.button("Import").clicked() {
                            self.handle_import_theme();
                        }
                    });
                });

                ui.add_space(tokens::SPACE_SM);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.render_notices(ui, snap);
                        self.render_hardware_stage(ui, snap);
                        ui.add_space(tokens::SPACE_MD);
                        self.render_workbench_tabs(ui);
                        ui.add_space(tokens::SPACE_MD);

                        match self.active_tab {
                            EditorTab::QuickTune => self.render_quick_tune(ui),
                            EditorTab::AllColors => self.render_all_colors(ui),
                            EditorTab::System => self.render_system_panel(ui),
                        }
                    });
            });
    }

    fn render_notices(&mut self, ui: &mut egui::Ui, snap: &WorkerSnapshot) {
        if self.stock_lcd_running && !snap.write_paused {
            egui::Frame::new()
                .fill(tokens::NOTICE_BG)
                .stroke(Stroke::new(1.0, tokens::NOTICE_STROKE))
                .corner_radius(tokens::RADIUS_FRAME)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "Stock 3DxVirtualLCD.exe is running and will flash white screens on app switches.",
                            )
                            .color(tokens::INK_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if !self.logon_task_installed
                                && ui
                                    .button("Block on Boot (UAC)")
                                    .on_hover_text(
                                        "Stops stock LCD now and installs an elevated logon task so it stays off after reboots",
                                    )
                                    .clicked()
                            {
                                self.handle_install_logon_task();
                            }
                            let stop_btn = egui::Button::new(
                                RichText::new("Stop Now (UAC)").color(tokens::ACCENT_INK),
                            )
                            .fill(tokens::ACCENT_FILL)
                            .stroke(Stroke::NONE)
                            .corner_radius(tokens::RADIUS_CONTROL);
                            if ui.add(stop_btn).clicked() {
                                self.handle_stop_stock_lcd();
                            }
                        });
                    });
                });
            ui.add_space(tokens::SPACE_SM);
        } else if let Some(notice) = &self.first_run_notice.clone() {
            egui::Frame::new()
                .fill(tokens::NOTICE_BG)
                .stroke(Stroke::new(1.0, tokens::NOTICE_STROKE))
                .corner_radius(tokens::RADIUS_FRAME)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(notice).color(tokens::INK_PRIMARY));
                        if ui.button("Stop Stock LCD Now (UAC)").clicked() {
                            self.handle_stop_stock_lcd();
                        }
                    });
                });
            ui.add_space(tokens::SPACE_SM);
        }

        if snap.write_paused {
            egui::Frame::new()
                .fill(tokens::PAUSED_BG)
                .stroke(Stroke::new(1.0, tokens::PAUSED_STROKE))
                .corner_radius(tokens::RADIUS_FRAME)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "Dark HUD rendering is paused (stock 3DxVirtualLCD restored).",
                            )
                            .color(tokens::INK_PRIMARY),
                        );
                        if ui.button("Resume Dark HUD").clicked() {
                            self.handle_stop_stock_lcd();
                            self.worker.send(WorkerCommand::SetPaused(false));
                            self.status_message =
                                Some(("Resumed SME Orbital HUD rendering.".to_string(), false));
                        }
                    });
                });
            ui.add_space(tokens::SPACE_SM);
        }
    }

    fn render_hardware_stage(&mut self, ui: &mut egui::Ui, snap: &WorkerSnapshot) {
        egui::Frame::new()
            .fill(tokens::BG_WELL)
            .stroke(Stroke::new(1.0, tokens::HAIRLINE))
            .corner_radius(tokens::RADIUS_FRAME)
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                // Interactive machined LCD bezel pocket
                let avail_w = ui.available_width();
                let bezel_pad = 10.0;
                let max_img_w = (avail_w - bezel_pad * 2.0 - 4.0).max(320.0);
                let target_scale = if self.preview_scale_x125 { 1.25 } else { 1.0 };
                let img_w = (HUD_WIDTH as f32 * target_scale).min(max_img_w);
                let img_h = img_w * (HUD_HEIGHT as f32 / HUD_WIDTH as f32);

                let mut clicked_key: Option<String> = None;

                ui.vertical_centered(|ui| {
                    egui::Frame::new()
                        .fill(tokens::BG_BEZEL)
                        .stroke(Stroke::new(1.5, tokens::HAIRLINE_STRONG))
                        .corner_radius(tokens::RADIUS_BEZEL)
                        .inner_margin(Margin::same(bezel_pad as i8))
                        .show(ui, |ui| {
                            let (img_rect, _) =
                                ui.allocate_exact_size(Vec2::new(img_w, img_h), Sense::hover());

                            if let Some(tex) = &self.preview_tex {
                                ui.painter().image(
                                    tex.id(),
                                    img_rect,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            }

                            // Interactive 12-key hotzones matching renderer geometry cleanly
                            let sx = img_rect.width() / HUD_WIDTH as f32;
                            let sy = img_rect.height() / HUD_HEIGHT as f32;

                            for i in 0..6 {
                                let row = (i / 3) as f32;
                                let col = (i % 3) as f32;
                                let y = 33.0 + row * 58.0;

                                for (bank_x, vkey) in
                                    [(6.0 + col * 104.0, LEFT_KEYS[i]), (326.0 + col * 104.0, RIGHT_KEYS[i])]
                                {
                                    let krect = Rect::from_min_size(
                                        Pos2::new(
                                            img_rect.left() + bank_x * sx,
                                            img_rect.top() + y * sy,
                                        ),
                                        Vec2::new(100.0 * sx, 54.0 * sy),
                                    );
                                    let resp = ui.interact(
                                        krect,
                                        ui.make_persistent_id(vkey),
                                        Sense::click(),
                                    );
                                    let is_sim = self.simulated_key.as_deref() == Some(vkey);
                                    if resp.hovered() || is_sim {
                                        let stroke_col = if is_sim {
                                            tokens::ACCENT
                                        } else {
                                            Color32::from_rgba_unmultiplied(217, 122, 43, 145)
                                        };
                                        ui.painter().rect_stroke(
                                            krect,
                                            CornerRadius::same(2),
                                            Stroke::new(1.0, stroke_col),
                                            StrokeKind::Inside,
                                        );
                                    }
                                    if resp.clicked() {
                                        clicked_key = Some(vkey.to_string());
                                    }
                                    resp.on_hover_text(format!("{vkey} · Click to toggle press"));
                                }
                            }
                        });
                });

                if let Some(k) = clicked_key {
                    self.toggle_simulated_key(&k);
                }

                ui.add_space(7.0);

                // Integrated 1-line hardware bar below LCD
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("640×150")
                            .monospace()
                            .small()
                            .color(tokens::INK_MUTED),
                    );
                    ui.separator();
                    filter_flag(ui, "Rot", snap.rot);
                    filter_flag(ui, "Pan", snap.pan);
                    filter_flag(ui, "Dom", snap.dom);

                    if let Some(k) = &self.simulated_key {
                        ui.separator();
                        ui.label(
                            RichText::new(format!("Held: {k}"))
                                .monospace()
                                .small()
                                .color(tokens::ACCENT),
                        );
                    } else {
                        ui.separator();
                        ui.label(
                            RichText::new("Click any key on display to test press")
                                .small()
                                .color(tokens::INK_MUTED),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Refresh").clicked() {
                            self.worker.send(WorkerCommand::ForceRefresh);
                        }
                        if ui
                            .selectable_label(self.preview_scale_x125, "1.25×")
                            .on_hover_text("Toggle 1.25× preview zoom")
                            .clicked()
                        {
                            self.preview_scale_x125 = !self.preview_scale_x125;
                        }
                        let v2_active = self.simulated_key.as_deref() == Some("V3DK_2");
                        let btn_txt = if self.simulated_key.is_some() {
                            "Clear press"
                        } else {
                            "Test V3DK_2"
                        };
                        if ui
                            .selectable_label(v2_active || self.simulated_key.is_some(), btn_txt)
                            .clicked()
                        {
                            if self.simulated_key.is_some() {
                                self.simulated_key = None;
                                self.worker.send(WorkerCommand::SetSimulatedPress(None));
                            } else {
                                self.toggle_simulated_key("V3DK_2");
                            }
                        }
                    });
                });
            });
    }

    fn render_workbench_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            tab_button(
                ui,
                &mut self.active_tab,
                EditorTab::QuickTune,
                "Quick tune",
            );
            ui.add_space(tokens::SPACE_MD);
            tab_button(
                ui,
                &mut self.active_tab,
                EditorTab::AllColors,
                "All colors",
            );
            ui.add_space(tokens::SPACE_MD);
            tab_button(
                ui,
                &mut self.active_tab,
                EditorTab::System,
                "System & startup",
            );
        });
        draw_hairline(ui, tokens::HAIRLINE);
    }

    fn render_quick_tune(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let header_matched_canvas = self.state.theme.header == self.state.theme.canvas;
        let icon_matched_text = self.state.theme.icon_light == self.state.theme.text;

        // 4 primary surface tones — clean focal cards instead of an immediate 19-row form
        ui.columns(4, |cols| {
            changed |= swatch_well(&mut cols[0], "Canvas", &mut self.state.theme.canvas);
            changed |= swatch_well(&mut cols[1], "Keycap", &mut self.state.theme.card_top);
            changed |= swatch_well(&mut cols[2], "Text", &mut self.state.theme.text);
            changed |= swatch_well(&mut cols[3], "Accent", &mut self.state.theme.accent);
        });

        // Keep paired quick-tune values synchronized cleanly when edited via Quick Tune
        if changed {
            self.state.theme.card_bottom = self.state.theme.card_top;
            self.state.theme.tray_accent = self.state.theme.accent;
            if header_matched_canvas {
                self.state.theme.header = self.state.theme.canvas;
            }
            if icon_matched_text {
                self.state.theme.icon_light = self.state.theme.text;
            }
        }

        ui.add_space(tokens::SPACE_MD);
        draw_hairline(ui, tokens::HAIRLINE);
        ui.add_space(tokens::SPACE_MD);

        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                section_subhead(ui, "Deck layout & typography");

                changed |= segmented_choice(
                    ui,
                    "Deck",
                    &mut self.state.theme.deck_style,
                    &[
                        (DeckStyle::Keycaps, "Keycaps"),
                        (DeckStyle::HairlineMatrix, "Hairline matrix"),
                    ],
                );
                ui.add_space(6.0);

                changed |= segmented_choice(
                    ui,
                    "Font",
                    &mut self.state.theme.header_font,
                    &[
                        (HeaderFont::SegoeUi, "Segoe UI"),
                        (HeaderFont::Consolas, "Consolas"),
                        (HeaderFont::Bahnschrift, "Bahnschrift"),
                    ],
                );
                ui.add_space(6.0);

                changed |= segmented_choice(
                    ui,
                    "Flags",
                    &mut self.state.theme.filter_style,
                    &[
                        (FilterStyle::MicroLeds, "LEDs"),
                        (FilterStyle::SquareTags, "Tags"),
                        (FilterStyle::ChamferTags, "Chamfer"),
                        (FilterStyle::LetterFlags, "Letters"),
                    ],
                );
                ui.add_space(8.0);

                changed |= hairline_slider(
                    ui,
                    "Corner radius",
                    &mut self.state.theme.card_radius,
                    0.0..=10.0,
                );
            });

            cols[1].vertical(|ui| {
                section_subhead(ui, "Hardware options");
                egui::Grid::new("quick_flags_grid")
                    .num_columns(2)
                    .spacing([14.0, 9.0])
                    .show(ui, |ui| {
                        changed |=
                            pill_toggle(ui, "45° chamfer", &mut self.state.theme.use_chamfer);
                        changed |=
                            pill_toggle(ui, "Borderless", &mut self.state.theme.borderless_cards);
                        ui.end_row();

                        changed |=
                            pill_toggle(ui, "Key indices 01-12", &mut self.state.theme.show_key_numbers);
                        changed |= pill_toggle(
                            ui,
                            "Bank divider",
                            &mut self.state.theme.show_center_tick,
                        );
                        ui.end_row();

                        changed |= pill_toggle(
                            ui,
                            "Corner brackets",
                            &mut self.state.theme.show_bank_brackets,
                        );
                        changed |= pill_toggle(
                            ui,
                            "Uppercase title",
                            &mut self.state.theme.header_uppercase,
                        );
                        ui.end_row();

                        changed |= pill_toggle(
                            ui,
                            "Bright pressed icon",
                            &mut self.state.theme.pressed_is_bright,
                        );
                        changed |=
                            pill_toggle(ui, "PID:C633 badge", &mut self.state.theme.show_pid_badge);
                        ui.end_row();
                    });
            });
        });

        if changed {
            self.apply_theme_change(true);
        }
    }

    fn render_all_colors(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let t = &mut self.state.theme;

        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                changed |= palette_group(
                    ui,
                    "palette_surface_grid",
                    "Surface & header",
                    &mut [
                        ("Canvas", &mut t.canvas),
                        ("Header bar", &mut t.header),
                        ("Header border", &mut t.header_border),
                        ("Header text", &mut t.header_text),
                        ("Accent", &mut t.accent),
                        ("Tray icon accent", &mut t.tray_accent),
                    ],
                );
                ui.add_space(tokens::SPACE_MD);
                changed |= palette_group(
                    ui,
                    "palette_empty_grid",
                    "Empty slots",
                    &mut [
                        ("Empty slot fill", &mut t.card_empty),
                        ("Empty slot border", &mut t.card_empty_border),
                    ],
                );
            });

            cols[1].vertical(|ui| {
                changed |= palette_group(
                    ui,
                    "palette_idle_grid",
                    "Keycaps (idle)",
                    &mut [
                        ("Keycap top", &mut t.card_top),
                        ("Keycap bottom", &mut t.card_bottom),
                        ("Keycap border", &mut t.card_border),
                        ("Key text", &mut t.text),
                        ("Icon light stroke", &mut t.icon_light),
                    ],
                );
                ui.add_space(tokens::SPACE_MD);
                changed |= palette_group(
                    ui,
                    "palette_pressed_grid",
                    "Pressed state",
                    &mut [
                        ("Pressed top", &mut t.card_pressed_top),
                        ("Pressed bottom", &mut t.card_pressed_bottom),
                        ("Pressed border", &mut t.card_pressed_border),
                        ("Pressed text", &mut t.pressed_text),
                        ("Pressed icon stroke", &mut t.pressed_icon_light),
                        ("Pressed highlight", &mut t.pressed_icon_highlight),
                    ],
                );
            });
        });

        if changed {
            self.apply_theme_change(true);
        }
    }

    fn render_system_panel(&mut self, ui: &mut egui::Ui) {
        let core_text = self
            .core_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| {
                "Not found (Ensure 3Dconnexion 3DxWare 10 is installed)".to_string()
            });

        // 1. Stock LCD Process Control
        let (stock_badge, stock_col) = if self.stock_lcd_running {
            ("Running", tokens::STATUS_WARN)
        } else {
            ("Stopped", tokens::STATUS_OK)
        };
        let mut stop_stock = false;
        let mut restart_stock = false;
        setting_card(
            ui,
            "Stock 3DxVirtualLCD.exe",
            "3Dconnexion's stock renderer writes white frames on window switches unless stopped.",
            Some((stock_badge, stock_col)),
            |ui| {
                if self.stock_lcd_running {
                    let btn = egui::Button::new(
                        RichText::new("Stop Stock LCD (UAC)").color(tokens::ACCENT_INK),
                    )
                    .fill(tokens::ACCENT_FILL)
                    .stroke(Stroke::NONE)
                    .corner_radius(tokens::RADIUS_CONTROL);
                    if ui.add(btn).clicked() {
                        stop_stock = true;
                    }
                } else if ui.button("Restart Stock LCD").clicked() {
                    restart_stock = true;
                }
            },
        );
        if stop_stock {
            self.handle_stop_stock_lcd();
        }
        if restart_stock {
            self.handle_restore_stock_lcd();
        }

        ui.add_space(tokens::SPACE_SM);

        // 2. Windows Auto-Launch
        let mut startup_toggled = false;
        let mut startup_val = self.state.startup_enabled;
        setting_card(
            ui,
            "Launch at Windows login",
            "Starts SME Orbital HUD silently in the system tray (--minimized) via HKCU Run.",
            None,
            |ui| {
                if pill_toggle_only(ui, &mut startup_val) {
                    startup_toggled = true;
                }
            },
        );
        if startup_toggled {
            self.state.startup_enabled = startup_val;
            match dxcore::set_startup_enabled(self.state.startup_enabled) {
                Ok(()) => {
                    let _ = theme::save_state(&self.state);
                    self.status_message = Some((
                        if self.state.startup_enabled {
                            "Enabled Windows startup launch (--minimized).".to_string()
                        } else {
                            "Removed Windows startup launch.".to_string()
                        },
                        false,
                    ));
                }
                Err(e) => {
                    self.state.startup_enabled = dxcore::is_startup_enabled();
                    self.status_message = Some((e, true));
                }
            }
        }

        ui.add_space(tokens::SPACE_SM);

        // 3. Elevated Logon Blocker Task
        let (task_badge, task_col) = if self.logon_task_installed {
            ("Installed", tokens::STATUS_OK)
        } else {
            ("Not installed", tokens::INK_MUTED)
        };
        let mut install_task = false;
        let mut remove_task = false;
        setting_card(
            ui,
            "Zero-flash boot blocker task",
            "Stops uiAccess stock 3DxVirtualLCD.exe 6s after login without prompting UAC on boot.",
            Some((task_badge, task_col)),
            |ui| {
                if self.logon_task_installed {
                    if ui.button("Remove Task (UAC)").clicked() {
                        remove_task = true;
                    }
                } else if ui.button("Install Task (UAC)").clicked() {
                    install_task = true;
                }
            },
        );
        if install_task {
            self.handle_install_logon_task();
        }
        if remove_task {
            self.handle_remove_logon_task();
        }

        ui.add_space(tokens::SPACE_SM);

        // 4. TIFF Payload Compression
        let mut comp_toggled = false;
        let mut comp_val = self.state.compress_tiff;
        setting_card(
            ui,
            "Compress TIFF output (LZW)",
            "Cuts sp3.lcdcfg.tiff from 288 KB to ~15-40 KB per frame. Disable if your hardware stops updating.",
            None,
            |ui| {
                if pill_toggle_only(ui, &mut comp_val) {
                    comp_toggled = true;
                }
            },
        );
        if comp_toggled {
            self.state.compress_tiff = comp_val;
            self.worker.send(WorkerCommand::SetCompression(comp_val));
            let _ = theme::save_state(&self.state);
            self.status_message = Some((
                if comp_val {
                    "Enabled LZW TIFF compression (5).".to_string()
                } else {
                    "Switched back to uncompressed 24-bpp TIFF.".to_string()
                },
                false,
            ));
        }

        ui.add_space(tokens::SPACE_MD);
        draw_hairline(ui, tokens::HAIRLINE);
        ui.add_space(tokens::SPACE_SM);

        // 5. Driver Paths & Maintenance
        ui.horizontal(|ui| {
            section_subhead(ui, "Driver & storage paths");
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Open Config Folder").clicked() {
                    dxcore::open_folder_in_explorer(&dxcore::dark_mode_dir());
                }
                if ui
                    .button("Set 1-Frame Transitions")
                    .on_hover_text(
                        "Sets stock 3DxVirtualLCD animation frame counts to 1 inside user.config",
                    )
                    .clicked()
                {
                    match dxcore::disable_stock_animations() {
                        Ok(n) => {
                            self.status_message = Some((
                                format!("Updated {n} 3DxVirtualLCD user.config file(s)."),
                                false,
                            ));
                        }
                        Err(e) => self.status_message = Some((e, true)),
                    }
                }
            });
        });

        egui::Grid::new("sys_paths_grid")
            .num_columns(2)
            .spacing([16.0, 5.0])
            .show(ui, |ui| {
                ui.label(RichText::new("3DxWinCore").small().color(tokens::INK_MUTED));
                ui.label(RichText::new(&core_text).monospace().small().color(tokens::INK_SECONDARY));
                ui.end_row();

                ui.label(RichText::new("State file").small().color(tokens::INK_MUTED));
                ui.label(
                    RichText::new(theme::state_file_path().display().to_string())
                        .monospace()
                        .small()
                        .color(tokens::INK_SECONDARY),
                );
                ui.end_row();

                ui.label(RichText::new("Hardware output").small().color(tokens::INK_MUTED));
                ui.label(
                    RichText::new(dxcore::tiff_path().display().to_string())
                        .monospace()
                        .small()
                        .color(tokens::INK_SECONDARY),
                );
                ui.end_row();
            });
    }
}

// --- Custom hardware-styled UI widgets ---

fn draw_device_mark(ui: &mut egui::Ui, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(22.0, 20.0), Sense::hover());
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(4),
        tokens::BG_BEZEL,
        Stroke::new(1.0, tokens::HAIRLINE_STRONG),
        StrokeKind::Inside,
    );
    // 3x2 tactile micro key matrix emblem
    for row in 0..2 {
        for col in 0..3 {
            let kx = rect.left() + 3.5 + col as f32 * 5.5;
            let ky = rect.top() + 5.0 + row as f32 * 5.5;
            let fill = if row == 0 && col == 1 {
                accent
            } else {
                tokens::INK_MUTED
            };
            p.rect_filled(
                Rect::from_min_size(Pos2::new(kx, ky), Vec2::new(4.0, 3.8)),
                CornerRadius::same(1),
                fill,
            );
        }
    }
}

fn draw_hairline(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, color));
}

fn section_subhead(ui: &mut egui::Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .size(12.5)
            .strong()
            .color(tokens::INK_SECONDARY),
    );
    ui.add_space(6.0);
}

fn telemetry_kv(ui: &mut egui::Ui, key: &str, val: &str, val_col: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).small().color(tokens::INK_MUTED));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(val).small().color(val_col));
        });
    });
}

fn filter_flag(ui: &mut egui::Ui, label: &str, active: bool) {
    let col = if active {
        tokens::ACCENT
    } else {
        tokens::INK_MUTED
    };
    ui.label(RichText::new(label).monospace().small().color(col));
}

fn tab_button(ui: &mut egui::Ui, current: &mut EditorTab, target: EditorTab, label: &str) {
    let is_active = *current == target;
    let col = if is_active {
        tokens::INK_PRIMARY
    } else {
        tokens::INK_SECONDARY
    };
    let text = if is_active {
        RichText::new(label).size(13.0).strong().color(col)
    } else {
        RichText::new(label).size(13.0).color(col)
    };
    let res = ui.add(
        egui::Button::new(text)
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .min_size(Vec2::new(0.0, 26.0)),
    );
    if res.hovered() && !is_active {
        ui.painter().hline(
            res.rect.x_range(),
            res.rect.bottom() - 1.0,
            Stroke::new(1.0, tokens::HAIRLINE_STRONG),
        );
    }
    if is_active {
        ui.painter().hline(
            res.rect.x_range(),
            res.rect.bottom() - 1.0,
            Stroke::new(2.0, tokens::ACCENT),
        );
    }
    if res.clicked() {
        *current = target;
    }
}

fn draw_preset_row(
    ui: &mut egui::Ui,
    preset: PresetId,
    cfg: &ThemeConfig,
    selected: bool,
) -> bool {
    let w = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());

    let fill = if selected {
        tokens::BG_SURFACE_ACTIVE
    } else if response.hovered() {
        tokens::BG_SURFACE_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::new(1.0, tokens::ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0, tokens::HAIRLINE_STRONG)
    } else {
        Stroke::NONE
    };

    let p = ui.painter();
    p.rect(
        rect,
        tokens::RADIUS_CONTROL,
        fill,
        stroke,
        StrokeKind::Inside,
    );

    p.text(
        Pos2::new(rect.left() + 9.0, rect.top() + 7.0),
        egui::Align2::LEFT_TOP,
        preset.display_name(),
        FontId::proportional(13.0),
        tokens::INK_PRIMARY,
    );
    p.text(
        Pos2::new(rect.left() + 9.0, rect.top() + 22.0),
        egui::Align2::LEFT_TOP,
        preset.subtitle(),
        FontId::proportional(10.5),
        tokens::INK_MUTED,
    );

    // Three sleek miniature palette bars on right edge
    let chips = [cfg.canvas, cfg.card_top, cfg.accent];
    let mut sx = rect.right() - 10.0 - 24.0;
    let sy = rect.center().y - 6.0;
    for sc in chips {
        let r = Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(6.0, 12.0));
        p.rect(
            r,
            CornerRadius::same(1),
            Color32::from_rgb(sc.r, sc.g, sc.b),
            Stroke::new(0.75, tokens::HAIRLINE_STRONG),
            StrokeKind::Inside,
        );
        sx += 8.0;
    }

    response.clicked()
}

fn swatch_well(ui: &mut egui::Ui, label: &str, color: &mut RgbaColor) -> bool {
    let mut changed = false;
    egui::Frame::new()
        .fill(tokens::BG_WELL)
        .stroke(Stroke::new(1.0, tokens::HAIRLINE))
        .corner_radius(tokens::RADIUS_FRAME)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                egui::Frame::new()
                    .stroke(Stroke::new(1.0, tokens::HAIRLINE_STRONG))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(1))
                    .show(ui, |ui| {
                        let mut rgb = color.to_rgb_array();
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            color.set_from_rgb_array(rgb);
                            changed = true;
                        }
                    });
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(label).size(12.5).color(tokens::INK_PRIMARY));
                    ui.label(
                        RichText::new(color.to_hex())
                            .monospace()
                            .small()
                            .color(tokens::INK_MUTED),
                    );
                });
            });
        });
    changed
}

fn segmented_choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: &str,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(42.0, 24.0),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(label).small().color(tokens::INK_SECONDARY));
            },
        );

        egui::Frame::new()
            .fill(tokens::BG_BEZEL)
            .stroke(Stroke::new(1.0, tokens::HAIRLINE))
            .corner_radius(tokens::RADIUS_CONTROL)
            .inner_margin(Margin::same(2))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for &(val, text) in options {
                    let active = *current == val;
                    let btn = egui::Button::new(
                        RichText::new(text)
                            .small()
                            .color(if active {
                                tokens::INK_PRIMARY
                            } else {
                                tokens::INK_SECONDARY
                            }),
                    )
                    .fill(if active {
                        tokens::BG_SURFACE_ACTIVE
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(if active {
                        Stroke::new(1.0, tokens::ACCENT)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(3))
                    .min_size(Vec2::new(0.0, 20.0));

                    if ui.add(btn).clicked() && !active {
                        *current = val;
                        changed = true;
                    }
                }
            });
    });
    changed
}

fn hairline_slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).small().color(tokens::INK_SECONDARY));
        ui.add_space(6.0);

        let track_w = (ui.available_width() - 56.0).clamp(80.0, 210.0);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(track_w, 20.0), Sense::click_and_drag());

        let min = *range.start();
        let max = *range.end();
        let span = (max - min).max(0.001);

        if (response.dragged() || response.clicked())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let norm = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let snapped = ((min + norm * span) * 2.0).round() / 2.0;
            if (*value - snapped).abs() > f32::EPSILON {
                *value = snapped.clamp(min, max);
                changed = true;
            }
        }

        let norm = ((*value - min) / span).clamp(0.0, 1.0);
        let knob_x = rect.left() + norm * rect.width();
        let cy = rect.center().y;

        let p = ui.painter();
        p.hline(
            rect.x_range(),
            cy,
            Stroke::new(2.0, tokens::HAIRLINE_STRONG),
        );
        p.hline(rect.left()..=knob_x, cy, Stroke::new(2.0, tokens::ACCENT));

        let thumb_r = if response.hovered() || response.dragged() {
            6.0
        } else {
            5.0
        };
        p.circle(
            Pos2::new(knob_x, cy),
            thumb_r,
            tokens::INK_PRIMARY,
            Stroke::new(1.5, tokens::ACCENT),
        );

        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{value:.1} px"))
                    .monospace()
                    .small()
                    .color(tokens::INK_SECONDARY),
            );
        });
    });
    changed
}

fn pill_toggle_only(ui: &mut egui::Ui, checked: &mut bool) -> bool {
    let mut changed = false;
    let pill_w = 28.0;
    let pill_h = 16.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::click());

    if resp.clicked() {
        *checked = !*checked;
        changed = true;
    }

    let bg = if *checked {
        tokens::ACCENT_FILL
    } else {
        tokens::BG_SURFACE
    };
    let border = if *checked {
        tokens::ACCENT
    } else if resp.hovered() {
        tokens::HAIRLINE_STRONG
    } else {
        tokens::HAIRLINE
    };

    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(8),
        bg,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let dot_x = if *checked {
        rect.right() - 8.0
    } else {
        rect.left() + 8.0
    };
    let dot_col = if *checked {
        tokens::ACCENT_INK
    } else {
        tokens::INK_SECONDARY
    };
    p.circle_filled(Pos2::new(dot_x, rect.center().y), 5.0, dot_col);
    changed
}

fn pill_toggle(ui: &mut egui::Ui, label: &str, checked: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        changed |= pill_toggle_only(ui, checked);
        let lbl = ui
            .label(
                RichText::new(label)
                    .size(12.5)
                    .color(if *checked {
                        tokens::INK_PRIMARY
                    } else {
                        tokens::INK_SECONDARY
                    }),
            )
            .interact(Sense::click());
        if lbl.clicked() {
            *checked = !*checked;
            changed = true;
        }
    });
    changed
}

fn setting_card(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    status: Option<(&str, Color32)>,
    add_action: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::new()
        .fill(tokens::BG_WELL)
        .stroke(Stroke::new(1.0, tokens::HAIRLINE))
        .corner_radius(tokens::RADIUS_FRAME)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(title)
                                .size(13.0)
                                .strong()
                                .color(tokens::INK_PRIMARY),
                        );
                        if let Some((badge, col)) = status {
                            ui.add_space(6.0);
                            egui::Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 28))
                                .stroke(Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 120),
                                ))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(badge).small().color(col));
                                });
                        }
                    });
                    ui.label(RichText::new(description).small().color(tokens::INK_SECONDARY));
                });

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    add_action(ui);
                });
            });
        });
}

fn dropdown_menu(
    ui: &mut egui::Ui,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::InnerResponse<Option<()>> {
    let res = ui.menu_button(format!("{label}   "), add_contents);
    let r = res.response.rect;
    let cx = r.right() - 10.0;
    let cy = r.center().y + 1.0;
    let pts = vec![
        Pos2::new(cx - 3.5, cy - 2.0),
        Pos2::new(cx + 3.5, cy - 2.0),
        Pos2::new(cx, cy + 2.5),
    ];
    ui.painter().add(egui::Shape::convex_polygon(
        pts,
        tokens::INK_SECONDARY,
        Stroke::NONE,
    ));
    res
}

fn palette_group(
    ui: &mut egui::Ui,
    grid_id: &str,
    title: &str,
    rows: &mut [(&str, &mut RgbaColor)],
) -> bool {
    section_subhead(ui, title);
    let mut changed = false;
    egui::Grid::new(grid_id)
        .num_columns(2)
        .spacing([18.0, 7.0])
        .show(ui, |ui| {
            for (label, col) in rows {
                changed |= color_row(ui, label, col);
                ui.end_row();
            }
        });
    changed
}

fn color_row(ui: &mut egui::Ui, label: &str, color: &mut RgbaColor) -> bool {
    ui.label(RichText::new(label).color(tokens::INK_SECONDARY));
    let mut rgb = color.to_rgb_array();
    let changed = ui
        .horizontal(|ui| {
            let ch = ui.color_edit_button_srgb(&mut rgb).changed();
            ui.label(
                RichText::new(color.to_hex())
                    .monospace()
                    .small()
                    .color(tokens::INK_MUTED),
            );
            ch
        })
        .inner;
    if changed {
        color.set_from_rgb_array(rgb);
    }
    changed
}

fn apply_app_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fonts_dir = PathBuf::from(
        std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows")),
    )
    .join("Fonts");

    let segoe_path = fonts_dir.join("segoeui.ttf");
    if let Ok(bytes) = std::fs::read(&segoe_path) {
        fonts
            .font_data
            .insert("SegoeUI".to_owned(), FontData::from_owned(bytes).into());
        if let Some(vec) = fonts.families.get_mut(&FontFamily::Proportional) {
            vec.insert(0, "SegoeUI".to_owned());
        }
    }

    let consola_path = fonts_dir.join("consola.ttf");
    if let Ok(bytes) = std::fs::read(&consola_path) {
        fonts
            .font_data
            .insert("Consolas".to_owned(), FontData::from_owned(bytes).into());
        if let Some(vec) = fonts.families.get_mut(&FontFamily::Monospace) {
            vec.insert(0, "Consolas".to_owned());
        }
    }

    ctx.set_fonts(fonts);
}

fn apply_app_visuals(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(12.5));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(11.5));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(11.5));
    style.spacing.button_padding = Vec2::new(9.0, 4.0);
    style.spacing.interact_size.y = 24.0;

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = tokens::BG_CANVAS;
    visuals.panel_fill = tokens::BG_CANVAS;
    visuals.extreme_bg_color = tokens::BG_BEZEL;
    visuals.faint_bg_color = tokens::BG_WELL;

    visuals.widgets.noninteractive.bg_fill = tokens::BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tokens::HAIRLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = tokens::RADIUS_CONTROL;

    visuals.widgets.inactive.bg_fill = tokens::BG_SURFACE;
    visuals.widgets.inactive.weak_bg_fill = tokens::BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens::HAIRLINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    visuals.widgets.inactive.corner_radius = tokens::RADIUS_CONTROL;
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = tokens::BG_SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = tokens::BG_SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens::HAIRLINE_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    visuals.widgets.hovered.corner_radius = tokens::RADIUS_CONTROL;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = tokens::ACCENT_FILL;
    visuals.widgets.active.weak_bg_fill = tokens::ACCENT_FILL;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, tokens::ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, tokens::ACCENT_INK);
    visuals.widgets.active.corner_radius = tokens::RADIUS_CONTROL;

    visuals.selection.bg_fill = tokens::BG_SURFACE_ACTIVE;
    visuals.selection.stroke = Stroke::new(1.0, tokens::ACCENT);

    style.visuals = visuals;
    ctx.set_style_of(egui::Theme::Dark, style);
}
