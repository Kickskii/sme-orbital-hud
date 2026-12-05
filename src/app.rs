use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, ColorImage, RichText, Stroke, TextureHandle, TextureOptions, Vec2};

use crate::dxcore::{self, StopResult};
use crate::renderer::{HUD_HEIGHT, HUD_WIDTH};
use crate::theme::{
    self, AppState, FilterStyle, HeaderFont, NamedThemeFile, PresetId, RgbaColor, ThemeConfig,
};
use crate::tray::{TrayAction, TrayController};
use crate::worker::{WorkerCommand, WorkerHandle};

#[derive(Debug, Clone)]
pub enum IpcCommand {
    ShowWindow,
    ReloadStateFromDisk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorTab {
    Palette,
    Geometry,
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

    simulate_press: bool,
    preview_scale_x125: bool,
    save_theme_name: String,
    active_tab: EditorTab,

    core_dir: Option<PathBuf>,
    stock_lcd_running: bool,
    logon_task_installed: bool,
    last_sys_poll: Instant,

    status_message: Option<(String, bool)>, // (msg, is_warning)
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
            simulate_press: false,
            preview_scale_x125: false,
            save_theme_name: "My Custom Theme".to_string(),
            active_tab: EditorTab::Palette,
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

    fn handle_stop_stock_lcd(&mut self) {
        match dxcore::stop_process_by_name("3DxVirtualLCD.exe") {
            StopResult::Stopped | StopResult::NotRunning => {
                self.stock_lcd_running = false;
                self.first_run_notice = None;
                self.worker.send(WorkerCommand::SetPaused(false));
                self.status_message = Some(("Stock 3DxVirtualLCD.exe stopped cleanly.".to_string(), false));
            }
            StopResult::NeedsElevation => {
                match dxcore::run_self_elevated("--elevated-stop-stock") {
                    Ok(true) => {
                        self.stock_lcd_running = dxcore::is_process_running("3DxVirtualLCD.exe");
                        self.first_run_notice = None;
                        self.worker.send(WorkerCommand::SetPaused(false));
                        self.status_message =
                            Some(("Stock 3DxVirtualLCD.exe stopped via Administrator UAC.".to_string(), false));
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
        if snap.frame_seq != self.last_frame_seq && snap.preview_rgba.len() == (HUD_WIDTH * HUD_HEIGHT * 4) as usize {
            let img = ColorImage::from_rgba_unmultiplied(
                [HUD_WIDTH as usize, HUD_HEIGHT as usize],
                &snap.preview_rgba,
            );
            match &mut self.preview_tex {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    self.preview_tex = Some(ctx.load_texture("hud_preview", img, TextureOptions::LINEAR));
                }
            }
            self.last_frame_seq = snap.frame_seq;
        }

        // Top Menu Bar
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Import Theme (.toml / .ini)...").clicked() {
                        ui.close();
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
                    if ui.button("Export Active Theme (.toml)...").clicked() {
                        ui.close();
                        let default_name = format!("{}.toml", self.state.active_preset.id());
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name(&default_name)
                            .add_filter("TOML theme", &["toml"])
                            .save_file()
                        {
                            let title = self
                                .state
                                .active_custom_name
                                .clone()
                                .unwrap_or_else(|| self.state.active_preset.display_name().to_string());
                            match theme::export_theme_file(&path, &title, &self.state.theme) {
                                Ok(()) => self.status_message = Some((format!("Exported to {}", path.display()), false)),
                                Err(e) => self.status_message = Some((e, true)),
                            }
                        }
                    }
                    if ui.button("Open Config Folder").clicked() {
                        ui.close();
                        dxcore::open_folder_in_explorer(&dxcore::dark_mode_dir());
                    }
                    ui.separator();
                    if ui.button("Minimize to Tray").clicked() {
                        ui.close();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                    if ui.button("Quit").clicked() {
                        ui.close();
                        self.quitting = true;
                        self.worker.shutdown();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });

                ui.menu_button("Restore", |ui| {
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
                        .on_hover_text("Pauses dark HUD, restarts 3Dconnexion stock LCD, and removes auto-launch")
                        .clicked()
                    {
                        ui.close();
                        self.handle_restore_stock_lcd();
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let com_col = if snap.com_connected {
                        Color32::from_rgb(76, 195, 138)
                    } else {
                        Color32::from_rgb(230, 162, 60)
                    };
                    let com_txt = if snap.com_connected {
                        "COM Connected"
                    } else {
                        "COM Fallback"
                    };
                    ui.label(RichText::new(com_txt).small().color(com_col));
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Profile: {}", snap.active_app))
                            .small()
                            .color(Color32::from_rgb(210, 214, 224)),
                    );
                });
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                // Notices & Status
                if let Some(notice) = &self.first_run_notice.clone() {
                    egui::Frame::group(ui.style())
                        .fill(Color32::from_rgb(44, 34, 20))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(168, 120, 44)))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(notice).color(Color32::from_rgb(250, 216, 150)));
                                if ui.button("Stop Stock LCD Now (UAC)").clicked() {
                                    self.handle_stop_stock_lcd();
                                }
                            });
                        });
                    ui.add_space(6.0);
                }

                if snap.write_paused {
                    egui::Frame::group(ui.style())
                        .fill(Color32::from_rgb(28, 38, 54))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(68, 114, 174)))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Dark HUD rendering is paused (stock 3DxVirtualLCD restored).");
                                if ui.button("Resume Dark HUD").clicked() {
                                    self.handle_stop_stock_lcd();
                                    self.worker.send(WorkerCommand::SetPaused(false));
                                    self.status_message = Some(("Resumed SME Orbital HUD rendering.".to_string(), false));
                                }
                            });
                        });
                    ui.add_space(6.0);
                }

                // Live 640x150 Hardware Preview Section
                egui::Frame::group(ui.style())
                    .fill(Color32::from_rgb(22, 22, 27))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(44, 44, 52)))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong("Live 640×150 Hardware LCD Preview");
                            ui.add_space(10.0);
                            if ui.checkbox(&mut self.simulate_press, "Simulate Key Press (V3DK_2)").changed() {
                                let sim = if self.simulate_press {
                                    Some("V3DK_2".to_string())
                                } else {
                                    None
                                };
                                self.worker.send(WorkerCommand::SetSimulatedPress(sim));
                            }
                            ui.checkbox(&mut self.preview_scale_x125, "1.25× Zoom");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Refresh Profile").clicked() {
                                    self.worker.send(WorkerCommand::ForceRefresh);
                                }
                            });
                        });
                        ui.add_space(6.0);

                        if let Some(tex) = &self.preview_tex {
                            let scale = if self.preview_scale_x125 { 1.25 } else { 1.0 };
                            let avail = ui.available_width();
                            let desired_w = (HUD_WIDTH as f32 * scale).min(avail);
                            let desired_h = desired_w * (HUD_HEIGHT as f32 / HUD_WIDTH as f32);
                            ui.image((tex.id(), Vec2::new(desired_w, desired_h)));
                        }
                    });

                ui.add_space(8.0);

                // Preset Strip
                egui::Frame::group(ui.style())
                    .fill(Color32::from_rgb(22, 22, 27))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(44, 44, 52)))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.strong("Hardware UI Presets");
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for preset in PresetId::BUILTINS {
                                let selected = self.state.active_preset == preset;
                                let label = format!("{}\n{}", preset.display_name(), preset.subtitle());
                                let btn = egui::Button::new(RichText::new(label).size(12.0))
                                    .min_size(Vec2::new(165.0, 42.0))
                                    .selected(selected);
                                if ui.add(btn).clicked() {
                                    self.select_builtin_preset(preset);
                                }
                            }
                        });

                        if !self.custom_themes.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Custom Themes:").small().color(Color32::GRAY));
                                let themes = self.custom_themes.clone();
                                for ct in themes {
                                    let selected = self.state.active_preset == PresetId::Custom
                                        && self.state.active_custom_name.as_deref() == Some(ct.name.as_str());
                                    if ui.selectable_label(selected, &ct.name).clicked() {
                                        self.select_custom_theme(&ct);
                                    }
                                    if ui.small_button("×").on_hover_text("Delete custom theme").clicked() {
                                        let _ = theme::delete_custom_theme(&ct.name);
                                        self.custom_themes = theme::list_custom_themes();
                                    }
                                    ui.add_space(4.0);
                                }
                            });
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Save current style as:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.save_theme_name)
                                    .desired_width(180.0),
                            );
                            if ui.button("Save Custom Theme").clicked() {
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
                                            self.status_message =
                                                Some((format!("Saved custom theme '{name}'"), false));
                                        }
                                        Err(e) => self.status_message = Some((e, true)),
                                    }
                                }
                            }
                        });
                    });

                ui.add_space(8.0);

                // Visual Theme Editor & System Tabs
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.active_tab, EditorTab::Palette, "Color Palette");
                    ui.selectable_value(&mut self.active_tab, EditorTab::Geometry, "Layout & Typography");
                    ui.selectable_value(&mut self.active_tab, EditorTab::System, "System & Startup");
                });
                ui.separator();

                match self.active_tab {
                    EditorTab::Palette => self.render_palette_editor(ui),
                    EditorTab::Geometry => self.render_geometry_editor(ui),
                    EditorTab::System => self.render_system_panel(ui),
                }

                if let Some((msg, is_warn)) = &self.status_message {
                    ui.add_space(8.0);
                    let col = if *is_warn {
                        Color32::from_rgb(245, 166, 35)
                    } else {
                        Color32::from_rgb(112, 198, 152)
                    };
                    ui.label(RichText::new(msg).color(col).small());
                }
            });
        });
    }
}

impl SmeOrbitalApp {
    fn render_palette_editor(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        egui::Grid::new("palette_grid")
            .num_columns(4)
            .spacing([24.0, 8.0])
            .show(ui, |ui| {
                changed |= color_row(ui, "Canvas", &mut self.state.theme.canvas);
                changed |= color_row(ui, "Header Bar", &mut self.state.theme.header);
                ui.end_row();

                changed |= color_row(ui, "Header Border", &mut self.state.theme.header_border);
                changed |= color_row(ui, "Header Text", &mut self.state.theme.header_text);
                ui.end_row();

                changed |= color_row(ui, "Accent", &mut self.state.theme.accent);
                changed |= color_row(ui, "Tray Icon Accent", &mut self.state.theme.tray_accent);
                ui.end_row();

                changed |= color_row(ui, "Keycap Top", &mut self.state.theme.card_top);
                changed |= color_row(ui, "Keycap Bottom", &mut self.state.theme.card_bottom);
                ui.end_row();

                changed |= color_row(ui, "Keycap Border", &mut self.state.theme.card_border);
                changed |= color_row(ui, "Key Text", &mut self.state.theme.text);
                ui.end_row();

                changed |= color_row(ui, "Empty Slot Fill", &mut self.state.theme.card_empty);
                changed |= color_row(ui, "Empty Slot Border", &mut self.state.theme.card_empty_border);
                ui.end_row();

                changed |= color_row(ui, "Pressed Top", &mut self.state.theme.card_pressed_top);
                changed |= color_row(ui, "Pressed Bottom", &mut self.state.theme.card_pressed_bottom);
                ui.end_row();

                changed |= color_row(ui, "Pressed Border", &mut self.state.theme.card_pressed_border);
                changed |= color_row(ui, "Pressed Text", &mut self.state.theme.pressed_text);
                ui.end_row();

                changed |= color_row(ui, "Icon Light Stroke", &mut self.state.theme.icon_light);
                changed |= color_row(ui, "Pressed Icon Stroke", &mut self.state.theme.pressed_icon_light);
                ui.end_row();

                changed |= color_row(ui, "Pressed Highlight", &mut self.state.theme.pressed_icon_highlight);
                ui.label("");
                ui.label("");
                ui.end_row();
            });

        if changed {
            self.apply_theme_change(true);
        }
    }

    fn render_geometry_editor(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        egui::Grid::new("geom_grid")
            .num_columns(2)
            .spacing([18.0, 8.0])
            .show(ui, |ui| {
                ui.label("Keycap Corner Radius:");
                changed |= ui
                    .add(egui::Slider::new(&mut self.state.theme.card_radius, 0.0..=10.0).suffix(" px"))
                    .changed();
                ui.end_row();

                ui.label("Header Font:");
                egui::ComboBox::from_id_salt("hdr_font")
                    .selected_text(format!("{:?}", self.state.theme.header_font))
                    .show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut self.state.theme.header_font, HeaderFont::SegoeUi, "Segoe UI").changed();
                        changed |= ui.selectable_value(&mut self.state.theme.header_font, HeaderFont::Consolas, "Consolas").changed();
                        changed |= ui.selectable_value(&mut self.state.theme.header_font, HeaderFont::Bahnschrift, "Bahnschrift").changed();
                    });
                ui.end_row();

                ui.label("Filter Indicator Style:");
                egui::ComboBox::from_id_salt("flt_style")
                    .selected_text(format!("{:?}", self.state.theme.filter_style))
                    .show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut self.state.theme.filter_style, FilterStyle::SquareTags, "Square Tags (Studio)").changed();
                        changed |= ui.selectable_value(&mut self.state.theme.filter_style, FilterStyle::MicroLeds, "Micro-LED Dots (Instrument)").changed();
                        changed |= ui.selectable_value(&mut self.state.theme.filter_style, FilterStyle::ChamferTags, "Chamfered Tags (Avionics)").changed();
                        changed |= ui.selectable_value(&mut self.state.theme.filter_style, FilterStyle::LetterFlags, "Letter Flags R P D (Monolith)").changed();
                    });
                ui.end_row();
            });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut self.state.theme.use_chamfer, "45° Chamfered Keycaps").changed();
            changed |= ui.checkbox(&mut self.state.theme.borderless_cards, "Borderless Keycaps").changed();
            changed |= ui.checkbox(&mut self.state.theme.show_key_numbers, "Show 01-12 Key Numbers").changed();
            changed |= ui.checkbox(&mut self.state.theme.show_center_tick, "Show Center Bank Divider").changed();
            changed |= ui.checkbox(&mut self.state.theme.show_bank_brackets, "Show Corner Bank Brackets").changed();
            changed |= ui.checkbox(&mut self.state.theme.show_pid_badge, "Show PID:C633 Badge").changed();
            changed |= ui.checkbox(&mut self.state.theme.header_uppercase, "Uppercase Header Title").changed();
            changed |= ui.checkbox(&mut self.state.theme.pressed_is_bright, "Bright Pressed Icon Mode").changed();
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
            .unwrap_or_else(|| "Not found (Ensure 3Dconnexion 3DxWare 10 is installed)".to_string());

        ui.label(format!("Resolved 3DxWinCore: {core_text}"));
        ui.label(format!(
            "State File: {}",
            theme::state_file_path().display()
        ));
        ui.label(format!(
            "Hardware Output: {}",
            dxcore::tiff_path().display()
        ));
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            let lcd_status = if self.stock_lcd_running {
                RichText::new("Stock 3DxVirtualLCD.exe: RUNNING (may cause bright flashes)")
                    .color(Color32::from_rgb(245, 166, 35))
            } else {
                RichText::new("Stock 3DxVirtualLCD.exe: STOPPED")
                    .color(Color32::from_rgb(112, 198, 152))
            };
            ui.label(lcd_status);
            if self.stock_lcd_running && ui.button("Stop Stock LCD").clicked() {
                self.handle_stop_stock_lcd();
            }
            if !self.stock_lcd_running && ui.button("Restart Stock LCD").clicked() {
                self.handle_restore_stock_lcd();
            }
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Disable Stock 16-Frame Animations (user.config)").clicked() {
                match dxcore::disable_stock_animations() {
                    Ok(n) => {
                        self.status_message = Some((format!("Updated {n} 3DxVirtualLCD user.config file(s)."), false));
                    }
                    Err(e) => self.status_message = Some((e, true)),
                }
            }
        });

        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut self.state.startup_enabled,
                "Launch SME Orbital HUD automatically on Windows startup (--minimized)",
            )
            .changed()
        {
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

        ui.horizontal(|ui| {
            if self.logon_task_installed {
                ui.label(RichText::new("Elevated Logon Blocker Task: INSTALLED").color(Color32::from_rgb(112, 198, 152)));
                if ui.button("Remove Logon Task (UAC)").clicked() {
                    let _ = dxcore::run_self_elevated("--elevated-remove-logon-task");
                    self.logon_task_installed = dxcore::is_logon_task_installed();
                }
            } else {
                ui.label("Elevated Logon Blocker Task: Not installed (optional zero-flash boot task)");
                if ui.button("Install Elevated Logon Task (UAC)").clicked() {
                    if let Ok(true) = dxcore::run_self_elevated("--elevated-install-logon-task") {
                        self.logon_task_installed = dxcore::is_logon_task_installed();
                        self.stock_lcd_running = dxcore::is_process_running("3DxVirtualLCD.exe");
                    }
                }
            }
        });
    }
}

fn color_row(ui: &mut egui::Ui, label: &str, color: &mut RgbaColor) -> bool {
    ui.label(label);
    let mut rgb = color.to_rgb_array();
    let changed = ui.horizontal(|ui| {
        let ch = ui.color_edit_button_srgb(&mut rgb).changed();
        ui.label(RichText::new(color.to_hex()).monospace().small().color(Color32::GRAY));
        ch
    }).inner;
    if changed {
        color.set_from_rgb_array(rgb);
    }
    changed
}

fn apply_app_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(19, 19, 23);
    visuals.panel_fill = Color32::from_rgb(19, 19, 23);
    visuals.extreme_bg_color = Color32::from_rgb(13, 13, 16);
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(26, 26, 32);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(34, 34, 41);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(46, 52, 64);
    visuals.widgets.active.bg_fill = Color32::from_rgb(62, 108, 168);
    visuals.selection.bg_fill = Color32::from_rgb(62, 108, 168);
    ctx.set_visuals(visuals);
}
