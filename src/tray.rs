use std::collections::HashMap;

use tray_icon::menu::{CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::theme::{PresetId, RgbaColor};

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowWindow,
    SelectPreset(PresetId),
    CycleNext,
    Quit,
}

pub struct TrayController {
    _tray: TrayIcon,
    _menu: Menu,
    preset_items: HashMap<PresetId, CheckMenuItem>,
    action_map: HashMap<MenuId, TrayAction>,
    last_accent: RgbaColor,
    last_preset: PresetId,
}

impl TrayController {
    pub fn new(initial_preset: PresetId, initial_accent: RgbaColor) -> Result<Self, String> {
        let menu = Menu::new();
        let mut action_map = HashMap::new();
        let mut preset_items = HashMap::new();

        let show_item = MenuItem::new("Open SME Orbital HUD", true, None);
        action_map.insert(show_item.id().clone(), TrayAction::ShowWindow);
        let _ = menu.append(&show_item);
        let _ = menu.append(&PredefinedMenuItem::separator());

        for preset in PresetId::BUILTINS {
            let item = CheckMenuItem::new(
                preset.display_name(),
                true,
                preset == initial_preset,
                None,
            );
            action_map.insert(item.id().clone(), TrayAction::SelectPreset(preset));
            preset_items.insert(preset, item.clone());
            let _ = menu.append(&item);
        }

        let custom_item = CheckMenuItem::new("Custom Theme", true, initial_preset == PresetId::Custom, None);
        action_map.insert(custom_item.id().clone(), TrayAction::SelectPreset(PresetId::Custom));
        preset_items.insert(PresetId::Custom, custom_item.clone());
        let _ = menu.append(&custom_item);

        let _ = menu.append(&PredefinedMenuItem::separator());

        let cycle_item = MenuItem::new("Cycle Next Preset", true, None);
        action_map.insert(cycle_item.id().clone(), TrayAction::CycleNext);
        let _ = menu.append(&cycle_item);

        let quit_item = MenuItem::new("Quit", true, None);
        action_map.insert(quit_item.id().clone(), TrayAction::Quit);
        let _ = menu.append(&quit_item);

        let icon = build_badge_icon(initial_accent)?;
        let tooltip = format!("SME Orbital HUD — {}", initial_preset.display_name());
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip(tooltip)
            .with_icon(icon)
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| format!("TrayIconBuilder failed: {e}"))?;

        Ok(Self {
            _tray: tray,
            _menu: menu,
            preset_items,
            action_map,
            last_accent: initial_accent,
            last_preset: initial_preset,
        })
    }

    pub fn sync_theme(&mut self, preset: PresetId, accent: RgbaColor) {
        if preset != self.last_preset {
            for (&p, item) in &self.preset_items {
                item.set_checked(p == preset);
            }
            let _ = self
                ._tray
                .set_tooltip(Some(format!("SME Orbital HUD — {}", preset.display_name())));
            self.last_preset = preset;
        }
        if accent != self.last_accent
            && let Ok(icon) = build_badge_icon(accent)
        {
            let _ = self._tray.set_icon(Some(icon));
            self.last_accent = accent;
        }
    }

    pub fn action_for_menu_id(&self, id: &MenuId) -> Option<TrayAction> {
        self.action_map.get(id).cloned()
    }
}

pub fn build_badge_icon(accent: RgbaColor) -> Result<Icon, String> {
    let rgba = build_badge_rgba(accent);
    Icon::from_rgba(rgba, 32, 32).map_err(|e| format!("Icon::from_rgba: {e}"))
}

pub fn build_badge_rgba(accent: RgbaColor) -> Vec<u8> {
    const W: usize = 32;
    const H: usize = 32;
    let mut rgba = vec![0u8; W * H * 4];

    for y in 0..H {
        for x in 0..W {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            if rounded_contains(fx, fy, 1.0, 1.0, 30.0, 30.0, 6.0) {
                let border = !rounded_contains(fx, fy, 2.5, 2.5, 27.0, 27.0, 4.5);
                let mut px = if border {
                    [72, 74, 86, 255]
                } else {
                    [22, 22, 26, 255]
                };

                if (5.0..=27.0).contains(&fx) && (6.0..=9.5).contains(&fy) {
                    px = [accent.r, accent.g, accent.b, 255];
                }
                for r in 0..2 {
                    for c in 0..3 {
                        let kx = 5.5 + c as f32 * 7.5;
                        let ky = 13.5 + r as f32 * 6.5;
                        if (kx..=kx + 6.0).contains(&fx) && (ky..=ky + 4.5).contains(&fy) {
                            px = if r == 0 && c == 1 {
                                [accent.r, accent.g, accent.b, 255]
                            } else {
                                [200, 206, 218, 255]
                            };
                        }
                    }
                }
                let idx = (y * W + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&px);
            }
        }
    }
    rgba
}

fn rounded_contains(px: f32, py: f32, rx: f32, ry: f32, rw: f32, rh: f32, rad: f32) -> bool {
    if px < rx || px > rx + rw || py < ry || py > ry + rh {
        return false;
    }
    let cx = if px < rx + rad {
        rx + rad
    } else if px > rx + rw - rad {
        rx + rw - rad
    } else {
        return true;
    };
    let cy = if py < ry + rad {
        ry + rad
    } else if py > ry + rh - rad {
        ry + rh - rad
    } else {
        return true;
    };
    (px - cx).powi(2) + (py - cy).powi(2) <= rad * rad
}
