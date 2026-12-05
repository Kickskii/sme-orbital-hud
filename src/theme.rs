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
            PresetId::Studio => "Matte charcoal & steel blue",
            PresetId::Instrument => "Carbon, Consolas & vermilion",
            PresetId::Avionics => "Chamfered telemetry & amber",
            PresetId::Monolith => "Pure OLED black & negative space",
            PresetId::Custom => "User-customized palette & layout",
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
                canvas: RgbaColor::rgb(0x0A, 0x0A, 0x0C),
                header: RgbaColor::rgb(0x0A, 0x0A, 0x0C),
                header_border: RgbaColor::rgb(0x1E, 0x1E, 0x24),
                header_text: RgbaColor::rgb(0xF0, 0xEF, 0xEA),
                accent: RgbaColor::rgb(0xFF, 0x4D, 0x2E),
                tray_accent: RgbaColor::rgb(0xFF, 0x4D, 0x2E),
                card_top: RgbaColor::rgb(0x16, 0x16, 0x1A),
                card_bottom: RgbaColor::rgb(0x16, 0x16, 0x1A),
                card_border: RgbaColor::rgb(0x25, 0x25, 0x2C),
                card_empty: RgbaColor::rgb(0x0E, 0x0E, 0x11),
                card_empty_border: RgbaColor::rgb(0x1A, 0x1A, 0x1F),
                card_pressed_top: RgbaColor::rgb(0xFF, 0x4D, 0x2E),
                card_pressed_bottom: RgbaColor::rgb(0xFF, 0x4D, 0x2E),
                card_pressed_border: RgbaColor::rgb(0xFF, 0x73, 0x5A),
                text: RgbaColor::rgb(0xE2, 0xE0, 0xD8),
                pressed_text: RgbaColor::rgb(0x0A, 0x0A, 0x0C),
                icon_light: RgbaColor::rgb(0xEA, 0xE8, 0xE0),
                pressed_icon_light: RgbaColor::rgb(0x0A, 0x0A, 0x0C),
                pressed_is_bright: true,
                pressed_icon_highlight: RgbaColor::rgb(0xFF, 0xE0, 0xD8),
                card_radius: 2.0,
                use_chamfer: false,
                borderless_cards: false,
                show_key_numbers: true,
                show_center_tick: true,
                show_bank_brackets: false,
                show_pid_badge: false,
                header_uppercase: true,
                header_font: HeaderFont::Consolas,
                filter_style: FilterStyle::MicroLeds,
            },
            PresetId::Avionics => Self {
                canvas: RgbaColor::rgb(0x05, 0x07, 0x0A),
                header: RgbaColor::rgb(0x08, 0x0C, 0x12),
                header_border: RgbaColor::rgb(0x17, 0x22, 0x30),
                header_text: RgbaColor::rgb(0xE6, 0xED, 0xF5),
                accent: RgbaColor::rgb(0xF5, 0xA6, 0x23),
                tray_accent: RgbaColor::rgb(0xF5, 0xA6, 0x23),
                card_top: RgbaColor::rgb(0x0C, 0x11, 0x18),
                card_bottom: RgbaColor::rgb(0x0C, 0x11, 0x18),
                card_border: RgbaColor::rgb(0x1A, 0x27, 0x36),
                card_empty: RgbaColor::rgb(0x07, 0x0A, 0x0F),
                card_empty_border: RgbaColor::rgb(0x11, 0x19, 0x24),
                card_pressed_top: RgbaColor::rgb(0xD9, 0x8E, 0x14),
                card_pressed_bottom: RgbaColor::rgb(0xC2, 0x7A, 0x0A),
                card_pressed_border: RgbaColor::rgb(0xFF, 0xC1, 0x4D),
                text: RgbaColor::rgb(0xC8, 0xD4, 0xE2),
                pressed_text: RgbaColor::rgb(0x08, 0x0A, 0x0D),
                icon_light: RgbaColor::rgb(0xD8, 0xE2, 0xEE),
                pressed_icon_light: RgbaColor::rgb(0x08, 0x0A, 0x0D),
                pressed_is_bright: true,
                pressed_icon_highlight: RgbaColor::rgb(0xFF, 0xF0, 0xCE),
                card_radius: 5.0,
                use_chamfer: true,
                borderless_cards: false,
                show_key_numbers: false,
                show_center_tick: false,
                show_bank_brackets: true,
                show_pid_badge: true,
                header_uppercase: true,
                header_font: HeaderFont::Bahnschrift,
                filter_style: FilterStyle::ChamferTags,
            },
            PresetId::Monolith => Self {
                canvas: RgbaColor::rgb(0x00, 0x00, 0x00),
                header: RgbaColor::rgb(0x00, 0x00, 0x00),
                header_border: RgbaColor::rgb(0x1C, 0x1E, 0x24),
                header_text: RgbaColor::rgb(0xF5, 0xF5, 0xF7),
                accent: RgbaColor::rgb(0xF5, 0xF5, 0xF7),
                tray_accent: RgbaColor::rgb(0xF5, 0xF5, 0xF7),
                card_top: RgbaColor::rgb(0x11, 0x12, 0x16),
                card_bottom: RgbaColor::rgb(0x11, 0x12, 0x16),
                card_border: RgbaColor::rgb(0x11, 0x12, 0x16),
                card_empty: RgbaColor::rgb(0x07, 0x08, 0x0A),
                card_empty_border: RgbaColor::rgb(0x07, 0x08, 0x0A),
                card_pressed_top: RgbaColor::rgb(0xF5, 0xF5, 0xF7),
                card_pressed_bottom: RgbaColor::rgb(0xF5, 0xF5, 0xF7),
                card_pressed_border: RgbaColor::rgb(0xF5, 0xF5, 0xF7),
                text: RgbaColor::rgb(0xD2, 0xD4, 0xDC),
                pressed_text: RgbaColor::rgb(0x00, 0x00, 0x00),
                icon_light: RgbaColor::rgb(0xEC, 0xEE, 0xF2),
                pressed_icon_light: RgbaColor::rgb(0x00, 0x00, 0x00),
                pressed_is_bright: true,
                pressed_icon_highlight: RgbaColor::rgb(0xFF, 0xFF, 0xFF),
                card_radius: 2.0,
                use_chamfer: false,
                borderless_cards: true,
                show_key_numbers: false,
                show_center_tick: false,
                show_bank_brackets: false,
                show_pid_badge: false,
                header_uppercase: false,
                header_font: HeaderFont::SegoeUi,
                filter_style: FilterStyle::LetterFlags,
            },
            PresetId::Studio | PresetId::Custom => Self {
                canvas: RgbaColor::rgb(0x16, 0x16, 0x19),
                header: RgbaColor::rgb(0x1D, 0x1D, 0x21),
                header_border: RgbaColor::rgb(0x2B, 0x2B, 0x32),
                header_text: RgbaColor::rgb(0xEC, 0xEC, 0xEF),
                accent: RgbaColor::rgb(0x3E, 0x6C, 0xA8),
                tray_accent: RgbaColor::rgb(0x5B, 0x8E, 0xD0),
                card_top: RgbaColor::rgb(0x22, 0x22, 0x27),
                card_bottom: RgbaColor::rgb(0x22, 0x22, 0x27),
                card_border: RgbaColor::rgb(0x32, 0x32, 0x39),
                card_empty: RgbaColor::rgb(0x1A, 0x1A, 0x1E),
                card_empty_border: RgbaColor::rgb(0x25, 0x25, 0x2B),
                card_pressed_top: RgbaColor::rgb(0x3E, 0x6C, 0xA8),
                card_pressed_bottom: RgbaColor::rgb(0x3E, 0x6C, 0xA8),
                card_pressed_border: RgbaColor::rgb(0x69, 0x9B, 0xE0),
                text: RgbaColor::rgb(0xD8, 0xD8, 0xDF),
                pressed_text: RgbaColor::rgb(0xFF, 0xFF, 0xFF),
                icon_light: RgbaColor::rgb(0xDC, 0xDC, 0xE3),
                pressed_icon_light: RgbaColor::rgb(0xFF, 0xFF, 0xFF),
                pressed_is_bright: false,
                pressed_icon_highlight: RgbaColor::rgb(0xFF, 0xFF, 0xFF),
                card_radius: 2.0,
                use_chamfer: false,
                borderless_cards: false,
                show_key_numbers: false,
                show_center_tick: false,
                show_bank_brackets: false,
                show_pid_badge: false,
                header_uppercase: false,
                header_font: HeaderFont::SegoeUi,
                filter_style: FilterStyle::SquareTags,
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
    pub theme: ThemeConfig,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            active_preset: PresetId::Studio,
            active_custom_name: None,
            startup_enabled: false,
            first_run_completed: false,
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
        assert_eq!(theme.canvas, RgbaColor::rgb(0x0A, 0x0A, 0x0C));
    }
}
