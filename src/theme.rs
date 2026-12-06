use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::dxcore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetId {
    Studio,
    Instrument,
    Avionics,
    Monolith,
    Custom,
}

impl PresetId {
    pub const BUILTINS: [PresetId; 4] = [
        PresetId::Studio,
        PresetId::Instrument,
        PresetId::Avionics,
        PresetId::Monolith,
    ];

    pub fn id(self) -> &'static str {
        match self {
            PresetId::Studio => "studio",
            PresetId::Instrument => "instrument",
            PresetId::Avionics => "avionics",
            PresetId::Monolith => "monolith",
            PresetId::Custom => "custom",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            PresetId::Studio => "Studio Pro",
            PresetId::Instrument => "Tactile Instrument",
            PresetId::Avionics => "Avionics HUD",
            PresetId::Monolith => "Monolith OLED",
            PresetId::Custom => "Custom Theme",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            PresetId::Studio => "Graphite & ivory invert",
            PresetId::Instrument => "Carbon & vermilion",
            PresetId::Avionics => "Obsidian & chamfered amber",
            PresetId::Monolith => "Hairline matrix OLED",
            PresetId::Custom => "Customized palette & layout",
        }
    }

    pub fn next_builtin(self) -> PresetId {
        match self {
            PresetId::Studio => PresetId::Instrument,
            PresetId::Instrument => PresetId::Avionics,
            PresetId::Avionics => PresetId::Monolith,
            PresetId::Monolith | PresetId::Custom => PresetId::Studio,
        }
    }

    pub fn parse_str(s: &str) -> Option<PresetId> {
        let norm: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        match norm.as_str() {
            "studio" | "studiopro" => Some(PresetId::Studio),
            "instrument" | "tactile" | "tactileinstrument" => Some(PresetId::Instrument),
            "avionics" | "avionicshud" | "hud" => Some(PresetId::Avionics),
            "monolith" | "monolitholed" | "oled" => Some(PresetId::Monolith),
            "custom" => Some(PresetId::Custom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeckStyle {
    #[default]
    Keycaps,
    HairlineMatrix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterStyle {
    SquareTags,
    MicroLeds,
    ChamferTags,
    LetterFlags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeaderFont {
    SegoeUi,
    Consolas,
    Bahnschrift,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        match hex.len() {
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Self::rgb(r, g, b))
            }
            8 => {
                let a = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let r = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let g = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let b = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Self::rgba(r, g, b, a))
            }
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.a, self.r, self.g, self.b)
        }
    }

    pub fn to_rgb_array(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }

    pub fn set_from_rgb_array(&mut self, rgb: [u8; 3]) {
        self.r = rgb[0];
        self.g = rgb[1];
        self.b = rgb[2];
        self.a = 255;
    }
}

impl fmt::Display for RgbaColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for RgbaColor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for RgbaColor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::from_hex(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid hex color '{s}'")))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub canvas: RgbaColor,
    pub header: RgbaColor,
    pub header_border: RgbaColor,
    pub header_text: RgbaColor,
    pub accent: RgbaColor,
    pub tray_accent: RgbaColor,
    pub card_top: RgbaColor,
    pub card_bottom: RgbaColor,
    pub card_border: RgbaColor,
    pub card_empty: RgbaColor,
    pub card_empty_border: RgbaColor,
    pub card_pressed_top: RgbaColor,
    pub card_pressed_bottom: RgbaColor,
    pub card_pressed_border: RgbaColor,
    pub text: RgbaColor,
    pub pressed_text: RgbaColor,
    pub icon_light: RgbaColor,
    pub pressed_icon_light: RgbaColor,
    pub pressed_is_bright: bool,
    pub pressed_icon_highlight: RgbaColor,
    pub card_radius: f32,
    pub use_chamfer: bool,
    pub borderless_cards: bool,
    pub show_key_numbers: bool,
    pub show_center_tick: bool,
    pub show_bank_brackets: bool,
    pub show_pid_badge: bool,
    pub header_uppercase: bool,
    pub header_font: HeaderFont,
    pub filter_style: FilterStyle,
    #[serde(default)]
    pub deck_style: DeckStyle,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self::from_preset(PresetId::Studio)
    }
}

impl ThemeConfig {
    pub fn from_preset(preset: PresetId) -> Self {
        match preset {
            PresetId::Instrument => Self {
                canvas: RgbaColor::rgb(0x10, 0x10, 0x11),
                header: RgbaColor::rgb(0x14, 0x13, 0x14),
                header_border: RgbaColor::rgb(0x28, 0x26, 0x24),
                header_text: RgbaColor::rgb(0xEE, 0xEA, 0xE2),
                accent: RgbaColor::rgb(0xE8, 0x52, 0x2E),
                tray_accent: RgbaColor::rgb(0xE8, 0x52, 0x2E),
                card_top: RgbaColor::rgb(0x19, 0x18, 0x17),
                card_bottom: RgbaColor::rgb(0x19, 0x18, 0x17),
                card_border: RgbaColor::rgb(0x2C, 0x29, 0x26),
                card_empty: RgbaColor::rgb(0x13, 0x12, 0x12),
                card_empty_border: RgbaColor::rgb(0x1E, 0x1C, 0x1B),
                card_pressed_top: RgbaColor::rgb(0xE8, 0x52, 0x2E),
                card_pressed_bottom: RgbaColor::rgb(0xE8, 0x52, 0x2E),
                card_pressed_border: RgbaColor::rgb(0xF5, 0x7A, 0x58),
                text: RgbaColor::rgb(0xE6, 0xE1, 0xD7),
                pressed_text: RgbaColor::rgb(0x10, 0x10, 0x11),
                icon_light: RgbaColor::rgb(0xEC, 0xE7, 0xDE),
                pressed_icon_light: RgbaColor::rgb(0x10, 0x10, 0x11),
                pressed_is_bright: true,
                pressed_icon_highlight: RgbaColor::rgb(0xFD, 0xE6, 0xDF),
                card_radius: 2.0,
                use_chamfer: false,
                borderless_cards: false,
                show_key_numbers: true,
                show_center_tick: true,
                show_bank_brackets: false,
                show_pid_badge: false,
                header_uppercase: false,
                header_font: HeaderFont::Consolas,
                filter_style: FilterStyle::LetterFlags,
                deck_style: DeckStyle::Keycaps,
            },
            PresetId::Avionics => Self {
                canvas: RgbaColor::rgb(0x09, 0x0D, 0x13),
                header: RgbaColor::rgb(0x0C, 0x12, 0x1A),
                header_border: RgbaColor::rgb(0x1B, 0x28, 0x38),
                header_text: RgbaColor::rgb(0xDE, 0xE7, 0xF0),
                accent: RgbaColor::rgb(0xE6, 0xA2, 0x2E),
                tray_accent: RgbaColor::rgb(0xE6, 0xA2, 0x2E),
                card_top: RgbaColor::rgb(0x0F, 0x17, 0x21),
                card_bottom: RgbaColor::rgb(0x0F, 0x17, 0x21),
                card_border: RgbaColor::rgb(0x1D, 0x2D, 0x3F),
                card_empty: RgbaColor::rgb(0x0B, 0x10, 0x17),
                card_empty_border: RgbaColor::rgb(0x14, 0x1E, 0x2B),
                card_pressed_top: RgbaColor::rgb(0xD9, 0x90, 0x1C),
                card_pressed_bottom: RgbaColor::rgb(0xC2, 0x7B, 0x12),
                card_pressed_border: RgbaColor::rgb(0xF5, 0xBC, 0x52),
                text: RgbaColor::rgb(0xCD, 0xD9, 0xE6),
                pressed_text: RgbaColor::rgb(0x09, 0x0D, 0x13),
                icon_light: RgbaColor::rgb(0xDA, 0xE3, 0xED),
                pressed_icon_light: RgbaColor::rgb(0x09, 0x0D, 0x13),
                pressed_is_bright: true,
                pressed_icon_highlight: RgbaColor::rgb(0xFC, 0xEF, 0xD2),
                card_radius: 4.5,
                use_chamfer: true,
                borderless_cards: false,
                show_key_numbers: false,
                show_center_tick: false,
                show_bank_brackets: true,
                show_pid_badge: false,
                header_uppercase: false,
                header_font: HeaderFont::Bahnschrift,
                filter_style: FilterStyle::LetterFlags,
                deck_style: DeckStyle::Keycaps,
            },
            PresetId::Monolith => Self {
                canvas: RgbaColor::rgb(0x07, 0x07, 0x09),
                header: RgbaColor::rgb(0x07, 0x07, 0x09),
                header_border: RgbaColor::rgb(0x1E, 0x20, 0x26),
                header_text: RgbaColor::rgb(0xED, 0xEE, 0xF2),
                accent: RgbaColor::rgb(0xEA, 0xEC, 0xF0),
                tray_accent: RgbaColor::rgb(0xD8, 0xDC, 0xE4),
                card_top: RgbaColor::rgb(0x11, 0x12, 0x16),
                card_bottom: RgbaColor::rgb(0x11, 0x12, 0x16),
                card_border: RgbaColor::rgb(0x1E, 0x20, 0x26),
                card_empty: RgbaColor::rgb(0x07, 0x07, 0x09),
                card_empty_border: RgbaColor::rgb(0x15, 0x16, 0x1A),
                card_pressed_top: RgbaColor::rgb(0xE8, 0xEA, 0xEF),
                card_pressed_bottom: RgbaColor::rgb(0xE8, 0xEA, 0xEF),
                card_pressed_border: RgbaColor::rgb(0xF4, 0xF5, 0xF8),
                text: RgbaColor::rgb(0xD4, 0xD7, 0xDF),
                pressed_text: RgbaColor::rgb(0x07, 0x07, 0x09),
                icon_light: RgbaColor::rgb(0xEB, 0xED, 0xF2),
                pressed_icon_light: RgbaColor::rgb(0x07, 0x07, 0x09),
                pressed_is_bright: true,
                pressed_icon_highlight: RgbaColor::rgb(0xFA, 0xFA, 0xFC),
                card_radius: 2.0,
                use_chamfer: false,
                borderless_cards: true,
                show_key_numbers: false,
                show_center_tick: true,
                show_bank_brackets: false,
                show_pid_badge: false,
                header_uppercase: false,
                header_font: HeaderFont::SegoeUi,
                filter_style: FilterStyle::LetterFlags,
                deck_style: DeckStyle::HairlineMatrix,
            },
            PresetId::Studio | PresetId::Custom => Self {
                canvas: RgbaColor::rgb(0x13, 0x14, 0x17),
                header: RgbaColor::rgb(0x13, 0x14, 0x17),
                header_border: RgbaColor::rgb(0x28, 0x2A, 0x30),
                header_text: RgbaColor::rgb(0xEC, 0xEA, 0xE4),
                accent: RgbaColor::rgb(0x63, 0x91, 0xC6),
                tray_accent: RgbaColor::rgb(0x63, 0x91, 0xC6),
                card_top: RgbaColor::rgb(0x1C, 0x1D, 0x21),
                card_bottom: RgbaColor::rgb(0x1C, 0x1D, 0x21),
                card_border: RgbaColor::rgb(0x2A, 0x2C, 0x33),
                card_empty: RgbaColor::rgb(0x15, 0x16, 0x1A),
                card_empty_border: RgbaColor::rgb(0x20, 0x22, 0x28),
                card_pressed_top: RgbaColor::rgb(0xE9, 0xE7, 0xE1),
                card_pressed_bottom: RgbaColor::rgb(0xE9, 0xE7, 0xE1),
                card_pressed_border: RgbaColor::rgb(0xF3, 0xF1, 0xEC),
                text: RgbaColor::rgb(0xDF, 0xDE, 0xD8),
                pressed_text: RgbaColor::rgb(0x13, 0x14, 0x17),
                icon_light: RgbaColor::rgb(0xE4, 0xE3, 0xDD),
                pressed_icon_light: RgbaColor::rgb(0x13, 0x14, 0x17),
                pressed_is_bright: true,
                pressed_icon_highlight: RgbaColor::rgb(0xF7, 0xF5, 0xF0),
                card_radius: 3.5,
                use_chamfer: false,
                borderless_cards: false,
                show_key_numbers: false,
                show_center_tick: true,
                show_bank_brackets: false,
                show_pid_badge: false,
                header_uppercase: false,
                header_font: HeaderFont::SegoeUi,
                filter_style: FilterStyle::LetterFlags,
                deck_style: DeckStyle::Keycaps,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub active_preset: PresetId,
    pub active_custom_name: Option<String>,
    pub startup_enabled: bool,
    pub first_run_completed: bool,
    pub compress_tiff: bool,
    pub theme: ThemeConfig,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            active_preset: PresetId::Studio,
            active_custom_name: None,
            startup_enabled: false,
            first_run_completed: false,
            compress_tiff: true,
            theme: ThemeConfig::from_preset(PresetId::Studio),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedThemeFile {
    pub name: String,
    #[serde(default)]
    pub base_preset: Option<PresetId>,
    pub theme: ThemeConfig,
}

pub fn state_file_path() -> PathBuf {
    dxcore::dark_mode_dir().join("state.toml")
}

pub fn themes_dir_path() -> PathBuf {
    dxcore::dark_mode_dir().join("themes")
}

pub fn load_or_init_state() -> AppState {
    let state_path = state_file_path();
    if state_path.exists()
        && let Ok(raw) = fs::read_to_string(&state_path)
        && let Ok(state) = toml::from_str::<AppState>(&raw)
    {
        return state;
    }

    // Attempt one-way migration from legacy theme.ini
    let mut state = AppState::default();
    let legacy_ini = dxcore::legacy_theme_ini_path();
    if legacy_ini.exists()
        && let Ok(ini) = fs::read_to_string(&legacy_ini)
    {
        let (preset, theme) = parse_legacy_theme_ini(&ini);
        state.active_preset = preset;
        state.theme = theme;
    }
    state.startup_enabled = dxcore::is_startup_enabled();
    let _ = save_state(&state);
    state
}

pub fn save_state(state: &AppState) -> Result<(), String> {
    let dir = dxcore::dark_mode_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create_dir_all({:?}): {e}", dir))?;
    let path = state_file_path();
    let body = toml::to_string_pretty(state).map_err(|e| format!("serialize state: {e}"))?;
    write_atomic(&path, body.as_bytes())
}

pub fn parse_legacy_theme_ini(raw: &str) -> (PresetId, ThemeConfig) {
    let mut preset = PresetId::Studio;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("preset")
            && let Some(p) = PresetId::parse_str(v)
        {
            preset = p;
        }
    }

    let mut theme = ThemeConfig::from_preset(preset);
    let mut customized = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let Some(c) = RgbaColor::from_hex(v) else {
            continue;
        };
        match k.trim().to_ascii_lowercase().as_str() {
            "canvascolor" => {
                theme.canvas = c;
                customized = true;
            }
            "headercolor" => {
                theme.header = c;
                customized = true;
            }
            "headerbordercolor" => {
                theme.header_border = c;
                customized = true;
            }
            "headertextcolor" => {
                theme.header_text = c;
                customized = true;
            }
            "accentcolor" => {
                theme.accent = c;
                theme.tray_accent = c;
                customized = true;
            }
            "cardtopcolor" => {
                theme.card_top = c;
                customized = true;
            }
            "cardbottomcolor" => {
                theme.card_bottom = c;
                customized = true;
            }
            "cardbordercolor" => {
                theme.card_border = c;
                customized = true;
            }
            "cardemptycolor" => {
                theme.card_empty = c;
                customized = true;
            }
            "cardemptybordercolor" => {
                theme.card_empty_border = c;
                customized = true;
            }
            "cardpressedtopcolor" => {
                theme.card_pressed_top = c;
                customized = true;
            }
            "cardpressedbottomcolor" => {
                theme.card_pressed_bottom = c;
                customized = true;
            }
            "cardpressedbordercolor" => {
                theme.card_pressed_border = c;
                customized = true;
            }
            "textcolor" => {
                theme.text = c;
                customized = true;
            }
            "iconlightcolor" => {
                theme.icon_light = c;
                customized = true;
            }
            _ => {}
        }
    }

    if customized {
        (PresetId::Custom, theme)
    } else {
        (preset, theme)
    }
}

pub fn list_custom_themes() -> Vec<NamedThemeFile> {
    let dir = themes_dir_path();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml"))
            && let Ok(raw) = fs::read_to_string(&p)
            && let Ok(parsed) = toml::from_str::<NamedThemeFile>(&raw)
        {
            out.push(parsed);
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn sanitize_theme_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "custom-theme".to_string()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

pub fn save_custom_theme(name: &str, base_preset: Option<PresetId>, theme: &ThemeConfig) -> Result<PathBuf, String> {
    let dir = themes_dir_path();
    fs::create_dir_all(&dir).map_err(|e| format!("create themes dir: {e}"))?;
    let file_stem = sanitize_theme_filename(name);
    let path = dir.join(format!("{file_stem}.toml"));
    let doc = NamedThemeFile {
        name: name.trim().to_string(),
        base_preset,
        theme: theme.clone(),
    };
    let body = toml::to_string_pretty(&doc).map_err(|e| format!("serialize theme: {e}"))?;
    write_atomic(&path, body.as_bytes())?;
    Ok(path)
}

pub fn delete_custom_theme(name: &str) -> Result<(), String> {
    let path = themes_dir_path().join(format!("{}.toml", sanitize_theme_filename(name)));
    if path.exists() {
        fs::remove_file(&path).map_err(|e| format!("remove theme: {e}"))?;
    }
    Ok(())
}

pub fn import_theme_file(path: &Path) -> Result<NamedThemeFile, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Failed reading {:?}: {e}", path))?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini")) {
        let (preset, theme) = parse_legacy_theme_ini(&raw);
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported Theme")
            .to_string();
        return Ok(NamedThemeFile {
            name,
            base_preset: Some(preset),
            theme,
        });
    }

    if let Ok(named) = toml::from_str::<NamedThemeFile>(&raw) {
        return Ok(named);
    }
    if let Ok(theme) = toml::from_str::<ThemeConfig>(&raw) {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported Theme")
            .to_string();
        return Ok(NamedThemeFile {
            name,
            base_preset: None,
            theme,
        });
    }
    Err("File is not a valid SME Orbital HUD .toml or .ini theme".to_string())
}

pub fn export_theme_file(path: &Path, name: &str, theme: &ThemeConfig) -> Result<(), String> {
    let doc = NamedThemeFile {
        name: name.to_string(),
        base_preset: None,
        theme: theme.clone(),
    };
    let body = toml::to_string_pretty(&doc).map_err(|e| format!("serialize theme: {e}"))?;
    write_atomic(path, body.as_bytes())
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("write {:?}: {e}", tmp))?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path).map_err(|e| format!("rename {:?}: {e}", path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_roundtrip_toml() {
        let mut st = AppState {
            active_preset: PresetId::Avionics,
            theme: ThemeConfig::from_preset(PresetId::Avionics),
            ..Default::default()
        };
        st.theme.accent = RgbaColor::rgb(0x12, 0x34, 0x56);
        let toml_str = toml::to_string_pretty(&st).expect("serialize");
        let parsed: AppState = toml::from_str(&toml_str).expect("deserialize");
        assert_eq!(parsed.active_preset, PresetId::Avionics);
        assert_eq!(parsed.theme.accent, RgbaColor::rgb(0x12, 0x34, 0x56));
        assert!(parsed.theme.use_chamfer);
    }

    #[test]
    fn imports_legacy_theme_ini_with_overrides() {
        let ini = "Preset=instrument\nAccentColor=#ff00aabb\n#CanvasColor=#ff112233\n";
        let (preset, theme) = parse_legacy_theme_ini(ini);
        assert_eq!(preset, PresetId::Custom);
        assert_eq!(theme.accent, RgbaColor::rgb(0x00, 0xAA, 0xBB));
        assert_eq!(theme.canvas, RgbaColor::rgb(0x10, 0x10, 0x11));
    }

    #[test]
    fn missing_compress_tiff_defaults_true_and_false_overrides() {
        let legacy_toml = "active_preset = \"studio\"\n";
        let st_default: AppState = toml::from_str(legacy_toml).expect("parse legacy");
        assert!(st_default.compress_tiff);

        let disabled_toml = "active_preset = \"studio\"\ncompress_tiff = false\n";
        let st_off: AppState = toml::from_str(disabled_toml).expect("parse disabled");
        assert!(!st_off.compress_tiff);
    }
}
