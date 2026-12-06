use std::collections::HashMap;
use std::path::PathBuf;

use cosmic_text::{
    Attrs, Buffer, Color as CosmicColor, Family, FontSystem, Metrics, Shaping, SwashCache, Weight,
    Wrap,
};
use image::{ImageBuffer, Rgba, imageops::FilterType};
use tiny_skia::{
    Color as SkiaColor, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap,
    Point, SpreadMode, Stroke, Transform,
};

use crate::com_profile::DecodedRgba;
use crate::lcdcfg::HudState;
use crate::theme::{DeckStyle, FilterStyle, HeaderFont, RgbaColor, ThemeConfig};

pub const HUD_WIDTH: u32 = 640;
pub const HUD_HEIGHT: u32 = 150;

pub const LEFT_KEYS: [&str; 6] = ["V3DK_1", "V3DK_2", "V3DK_3", "V3DK_7", "V3DK_8", "V3DK_9"];
pub const RIGHT_KEYS: [&str; 6] = ["V3DK_4", "V3DK_5", "V3DK_6", "V3DK_10", "V3DK_11", "V3DK_12"];
pub const ALL_KEYS: [&str; 12] = [
    "V3DK_1", "V3DK_2", "V3DK_3", "V3DK_4", "V3DK_5", "V3DK_6", "V3DK_7", "V3DK_8", "V3DK_9",
    "V3DK_10", "V3DK_11", "V3DK_12",
];

#[derive(Debug, Clone)]
pub struct CachedButtonRender {
    pub label: String,
    pub normal_icon: Option<DecodedRgba>,
    pub pressed_icon: Option<DecodedRgba>,
}

#[derive(Debug, Clone)]
pub struct CachedAppRenderAssets {
    pub display_title: String,
    pub app_icon: Option<DecodedRgba>,
    pub buttons: HashMap<String, CachedButtonRender>,
}

pub struct HudRenderer {
    font_system: FontSystem,
    swash_cache: SwashCache,
    base_key: Option<String>,
    base_pixmap: Option<Pixmap>,
}

impl HudRenderer {
    pub fn new() -> Self {
        let fonts_dir = PathBuf::from(
            std::env::var_os("WINDIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows")),
        )
        .join("Fonts");

        let mut sources = Vec::new();
        for file in [
            "segoeui.ttf",
            "seguisb.ttf",
            "segoeuib.ttf",
            "consola.ttf",
            "consolab.ttf",
            "bahnschrift.ttf",
        ] {
            let p = fonts_dir.join(file);
            if p.exists() {
                sources.push(cosmic_text::fontdb::Source::File(p));
            }
        }

        let font_system = if sources.is_empty() {
            FontSystem::new()
        } else {
            FontSystem::new_with_fonts(sources)
        };

        Self {
            font_system,
            swash_cache: SwashCache::new(),
            base_key: None,
            base_pixmap: None,
        }
    }

    pub fn invalidate_base(&mut self) {
        self.base_key = None;
        self.base_pixmap = None;
    }

    pub fn render_frame(
        &mut self,
        base_cache_key: &str,
        state: &HudState,
        assets: &CachedAppRenderAssets,
        theme: &ThemeConfig,
        force_rebuild_base: bool,
    ) -> Vec<u8> {
        let need_base = force_rebuild_base
            || self.base_pixmap.is_none()
            || self.base_key.as_deref() != Some(base_cache_key);

        if need_base {
            let mut pixmap = Pixmap::new(HUD_WIDTH, HUD_HEIGHT).expect("640x150 pixmap");
            pixmap.fill(to_skia_color(theme.canvas));

            self.draw_header(&mut pixmap, state, assets, theme);
            draw_chrome_guides(&mut pixmap, theme);
            self.draw_key_deck(&mut pixmap, state, assets, theme, false);

            self.base_pixmap = Some(pixmap);
            self.base_key = Some(base_cache_key.to_string());
        }

        let mut frame = self
            .base_pixmap
            .as_ref()
            .expect("base pixmap")
            .clone();

        if !state.pressed_keys.is_empty() {
            self.draw_key_deck(&mut frame, state, assets, theme, true);
        }

        // tiny-skia stores premultiplied RGBA; convert cleanly to straight RGBA for egui & TIFF
        let mut rgba = frame.take();
        unpremultiply_rgba(&mut rgba);
        rgba
    }

    fn draw_header(
        &mut self,
        pixmap: &mut Pixmap,
        state: &HudState,
        assets: &CachedAppRenderAssets,
        theme: &ThemeConfig,
    ) {
        if theme.header != theme.canvas {
            fill_rect(pixmap, 0.0, 0.0, 640.0, 27.0, theme.header);
            stroke_line(pixmap, 0.0, 27.5, 640.0, 27.5, 1.0, theme.header_border);
        } else {
            // Seamless canvas-matched header uses an architectural inset rule
            stroke_line(pixmap, 8.0, 27.5, 632.0, 27.5, 1.0, theme.header_border);
        }

        let mut text_left = 10.0f32;
        if let Some(icon) = &assets.app_icon {
            blit_scaled_rgba(pixmap, icon, 9.0, 4.0, 18.0, 18.0);
            text_left = 33.0;
        }

        let right_limit = self.draw_header_indicators(pixmap, state, theme);
        let mut title = assets.display_title.clone();
        if theme.header_uppercase {
            title = title.to_uppercase();
        }

        let (family, size, weight) = match theme.header_font {
            HeaderFont::Consolas => ("Consolas", 12.0, Weight::BOLD),
            HeaderFont::Bahnschrift => ("Bahnschrift", 12.5, Weight::BOLD),
            HeaderFont::SegoeUi => ("Segoe UI", 12.25, Weight::SEMIBOLD),
        };

        let avail_w = (right_limit - text_left).max(60.0);
        if theme.show_pid_badge {
            let measured = self
                .measure_text_width(&title, family, size, weight)
                .min(avail_w);
            let title_w = (measured + 4.0).min(avail_w);
            self.draw_text(
                pixmap,
                &title,
                text_left,
                2.0,
                title_w,
                24.0,
                family,
                size,
                weight,
                theme.header_text,
                TextAlign::Left,
                false,
            );
            let badge_x = text_left + title_w + 8.0;
            if badge_x + 54.0 < right_limit {
                let badge_col = mix_color(theme.header, theme.header_text, 0.42);
                self.draw_text(
                    pixmap,
                    "PID:C633",
                    badge_x,
                    2.5,
                    right_limit - badge_x,
                    23.0,
                    "Consolas",
                    9.5,
                    Weight::NORMAL,
                    badge_col,
                    TextAlign::Left,
                    false,
                );
            }
        } else {
            self.draw_text(
                pixmap,
                &title,
                text_left,
                2.0,
                avail_w,
                24.0,
                family,
                size,
                weight,
                theme.header_text,
                TextAlign::Left,
                false,
            );
        }
    }

    fn draw_header_indicators(
        &mut self,
        pixmap: &mut Pixmap,
        state: &HudState,
        theme: &ThemeConfig,
    ) -> f32 {
        match theme.filter_style {
            FilterStyle::MicroLeds => {
                let mut rx = 632.0;
                rx = self.draw_led_flag(pixmap, rx, "DOM", state.dom, theme);
                rx = self.draw_led_flag(pixmap, rx - 8.0, "PAN", state.pan, theme);
                rx = self.draw_led_flag(pixmap, rx - 8.0, "ROT", state.rot, theme);
                rx - 10.0
            }
            FilterStyle::LetterFlags => {
                let mut rx = 632.0;
                rx = self.draw_letter_flag(pixmap, rx, "D", state.dom, theme);
                rx = self.draw_letter_flag(pixmap, rx - 10.0, "P", state.pan, theme);
                rx = self.draw_letter_flag(pixmap, rx - 10.0, "R", state.rot, theme);
                rx - 12.0
            }
            FilterStyle::ChamferTags | FilterStyle::SquareTags => {
                let chamfer = theme.filter_style == FilterStyle::ChamferTags;
                let mut rx = 633.0;
                let gap = 4.0;
                let active_fill = mix_color(theme.header, theme.accent, 0.22);
                let active_border = mix_color(theme.header_border, theme.accent, 0.85);
                let active_text = mix_color(theme.header_text, theme.accent, 0.25);

                rx = self.draw_tag_box(
                    pixmap,
                    rx - 35.0,
                    5.0,
                    35.0,
                    17.0,
                    "DOM",
                    state.dom,
                    theme,
                    active_fill,
                    active_border,
                    active_text,
                    chamfer,
                );
                rx = self.draw_tag_box(
                    pixmap,
                    rx - 34.0 - gap,
                    5.0,
                    34.0,
                    17.0,
                    "PAN",
                    state.pan,
                    theme,
                    active_fill,
                    active_border,
                    active_text,
                    chamfer,
                );
                rx = self.draw_tag_box(
                    pixmap,
                    rx - 34.0 - gap,
                    5.0,
                    34.0,
                    17.0,
                    "ROT",
                    state.rot,
                    theme,
                    active_fill,
                    active_border,
                    active_text,
                    chamfer,
                );
                rx - 10.0
            }
        }
    }

    fn draw_led_flag(
        &mut self,
        pixmap: &mut Pixmap,
        right_edge: f32,
        label: &str,
        active: bool,
        theme: &ThemeConfig,
    ) -> f32 {
        const W: f32 = 34.0;
        let left = right_edge - W;
        let dot = if active {
            theme.accent
        } else {
            mix_color(theme.header, theme.header_border, 0.75)
        };
        let fg = if active {
            theme.header_text
        } else {
            mix_color(theme.header, theme.header_text, 0.34)
        };

        fill_circle(pixmap, left + 2.5, 13.5, 2.5, dot);
        self.draw_text(
            pixmap,
            label,
            left + 7.0,
            2.0,
            W - 6.0,
            24.0,
            "Consolas",
            9.5,
            Weight::BOLD,
            fg,
            TextAlign::Left,
            false,
        );
        left
    }

    fn draw_letter_flag(
        &mut self,
        pixmap: &mut Pixmap,
        right_edge: f32,
        letter: &str,
        active: bool,
        theme: &ThemeConfig,
    ) -> f32 {
        const W: f32 = 12.0;
        let left = right_edge - W;
        let fg = if active {
            theme.header_text
        } else {
            mix_color(theme.header, theme.header_text, 0.24)
        };
        self.draw_text(
            pixmap,
            letter,
            left,
            2.0,
            W,
            24.0,
            "Segoe UI",
            10.5,
            Weight::BOLD,
            fg,
            TextAlign::Center,
            false,
        );
        left
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tag_box(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: &str,
        active: bool,
        theme: &ThemeConfig,
        active_fill: RgbaColor,
        active_border: RgbaColor,
        active_text: RgbaColor,
        chamfer: bool,
    ) -> f32 {
        let fill = if active {
            active_fill
        } else {
            mix_color(theme.header, theme.card_top, 0.55)
        };
        let border = if active {
            active_border
        } else {
            mix_color(theme.header, theme.header_border, 0.8)
        };
        let fg = if active {
            active_text
        } else {
            mix_color(theme.header, theme.header_text, 0.34)
        };

        let path = if chamfer {
            chamfer_rect_path(x, y, w, h, 3.0)
        } else {
            rounded_rect_path(x, y, w, h, 1.5)
        };
        if let Some(p) = path {
            fill_path(pixmap, &p, fill);
            stroke_path(pixmap, &p, 1.0, border);
        }

        let font = if chamfer { "Bahnschrift" } else { "Segoe UI" };
        self.draw_text(
            pixmap,
            text,
            x,
            y + 1.0,
            w,
            h - 1.0,
            font,
            9.25,
            Weight::BOLD,
            fg,
            TextAlign::Center,
            false,
        );
        x
    }

    fn draw_key_deck(
        &mut self,
        pixmap: &mut Pixmap,
        state: &HudState,
        assets: &CachedAppRenderAssets,
        theme: &ThemeConfig,
        draw_only_pressed: bool,
    ) {
        for i in 0..6 {
            let row = (i / 3) as f32;
            let col = (i % 3) as f32;
            let y = 33.0 + row * 58.0;

            let x_left = 6.0 + col * 104.0;
            if !draw_only_pressed || state.pressed_keys.contains(LEFT_KEYS[i]) {
                self.draw_key_card(
                    pixmap,
                    x_left,
                    y,
                    100.0,
                    54.0,
                    LEFT_KEYS[i],
                    state,
                    assets,
                    theme,
                    draw_only_pressed,
                );
            }

            let x_right = 326.0 + col * 104.0;
            if !draw_only_pressed || state.pressed_keys.contains(RIGHT_KEYS[i]) {
                self.draw_key_card(
                    pixmap,
                    x_right,
                    y,
                    100.0,
                    54.0,
                    RIGHT_KEYS[i],
                    state,
                    assets,
                    theme,
                    draw_only_pressed,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_key_card(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        vkey: &str,
        state: &HudState,
        assets: &CachedAppRenderAssets,
        theme: &ThemeConfig,
        is_pressed: bool,
    ) {
        let btn = assets.buttons.get(vkey);
        let label = btn.map(|b| b.label.as_str()).unwrap_or("");
        let icon = btn.and_then(|b| {
            if is_pressed {
                b.pressed_icon.as_ref()
            } else {
                b.normal_icon.as_ref()
            }
        });
        let is_empty = label.trim().is_empty() && icon.is_none();

        if is_pressed {
            fill_rect(pixmap, x - 1.0, y - 1.0, w + 2.0, h + 2.0, theme.canvas);
        }

        let path = if theme.use_chamfer {
            chamfer_rect_path(x, y, w, h, theme.card_radius.max(2.0))
        } else {
            rounded_rect_path(x, y, w, h, theme.card_radius)
        };

        if let Some(p) = &path {
            if is_empty {
                if theme.deck_style != DeckStyle::HairlineMatrix {
                    fill_path(pixmap, p, theme.card_empty);
                    if !theme.borderless_cards {
                        stroke_path(pixmap, p, 1.0, theme.card_empty_border);
                    }
                }
                if theme.show_key_numbers {
                    self.draw_key_index_tag(pixmap, x, y, vkey, true, false, theme);
                }
                return;
            }

            if theme.deck_style == DeckStyle::HairlineMatrix && !is_pressed {
                // Hairline matrix leaves cells open on the canvas so only the matrix rules frame keys
            } else {
                let top_c = if is_pressed {
                    theme.card_pressed_top
                } else {
                    theme.card_top
                };
                let bot_c = if is_pressed {
                    theme.card_pressed_bottom
                } else {
                    theme.card_bottom
                };
                let brd_c = if is_pressed {
                    theme.card_pressed_border
                } else {
                    theme.card_border
                };

                if top_c == bot_c {
                    fill_path(pixmap, p, top_c);
                } else {
                    fill_path_vertical_gradient(pixmap, p, x, y, h, top_c, bot_c);
                }
                if !theme.borderless_cards || is_pressed {
                    stroke_path(pixmap, p, if is_pressed { 1.4 } else { 1.0 }, brd_c);
                }
            }
        }

        if theme.show_key_numbers {
            self.draw_key_index_tag(pixmap, x, y, vkey, false, is_pressed, theme);
        }

        let show_text =
            !state.button_style.eq_ignore_ascii_case("IconsOnly") && !label.trim().is_empty();
        let show_icon =
            !state.button_style.eq_ignore_ascii_case("TextOnly") && icon.is_some();

        if let Some(ic) = icon
            && show_icon
        {
            let target_box = if show_text { 22.0 } else { 28.0 };
            let scale = (target_box / ic.width.max(1) as f32)
                .min(target_box / ic.height.max(1) as f32);
            let dw = (ic.width as f32 * scale).max(1.0);
            let dh = (ic.height as f32 * scale).max(1.0);
            let ix = x + (w - dw) * 0.5;
            let iy = if show_text {
                y + 6.0 + (22.0 - dh) * 0.5
            } else {
                y + (h - dh) * 0.5
            };
            blit_scaled_rgba(pixmap, ic, ix, iy, dw, dh);
        }

        if show_text {
            let fg = if is_pressed {
                theme.pressed_text
            } else {
                theme.text
            };
            let font_size = if label.len() > 15 { 9.5 } else { 10.2 };
            let font_family = match theme.header_font {
                HeaderFont::Bahnschrift => "Bahnschrift",
                _ => "Segoe UI",
            };
            let weight = if is_pressed && theme.pressed_is_bright {
                Weight::BOLD
            } else {
                Weight::NORMAL
            };
            if show_icon {
                self.draw_text(
                    pixmap,
                    label,
                    x + 3.0,
                    y + 31.0,
                    w - 6.0,
                    19.0,
                    font_family,
                    font_size,
                    weight,
                    fg,
                    TextAlign::Center,
                    false,
                );
            } else {
                self.draw_text(
                    pixmap,
                    label,
                    x + 5.0,
                    y + 4.0,
                    w - 10.0,
                    h - 8.0,
                    font_family,
                    font_size,
                    weight,
                    fg,
                    TextAlign::Center,
                    true,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_key_index_tag(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        vkey: &str,
        is_empty: bool,
        is_pressed: bool,
        theme: &ThemeConfig,
    ) {
        let num = match vkey {
            "V3DK_1" => "01",
            "V3DK_2" => "02",
            "V3DK_3" => "03",
            "V3DK_4" => "04",
            "V3DK_5" => "05",
            "V3DK_6" => "06",
            "V3DK_7" => "07",
            "V3DK_8" => "08",
            "V3DK_9" => "09",
            "V3DK_10" => "10",
            "V3DK_11" => "11",
            "V3DK_12" => "12",
            _ => return,
        };
        let col = if is_pressed {
            mix_color(theme.card_pressed_top, theme.pressed_text, 0.55)
        } else if is_empty {
            mix_color(theme.card_empty, theme.text, 0.22)
        } else {
            mix_color(theme.card_top, theme.text, 0.34)
        };
        self.draw_text(
            pixmap,
            num,
            x + 4.0,
            y + 2.5,
            24.0,
            12.0,
            "Consolas",
            8.3,
            Weight::NORMAL,
            col,
            TextAlign::Left,
            false,
        );
    }

    fn measure_text_width(&mut self, text: &str, family: &str, size: f32, weight: Weight) -> f32 {
        let metrics = Metrics::new(size, (size * 1.25).ceil());
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(Some(420.0), Some(30.0));
        let attrs = Attrs::new().family(Family::Name(family)).weight(weight);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        buffer
            .layout_runs()
            .next()
            .map(|r| r.line_w)
            .unwrap_or(80.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        rx: f32,
        ry: f32,
        rw: f32,
        rh: f32,
        family: &str,
        size: f32,
        weight: Weight,
        color: RgbaColor,
        align: TextAlign,
        wrap: bool,
    ) {
        if text.is_empty() || rw <= 1.0 || rh <= 1.0 {
            return;
        }
        let line_h = (size * 1.25).ceil();
        let metrics = Metrics::new(size, line_h);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_wrap(if wrap { Wrap::WordOrGlyph } else { Wrap::None });
        buffer.set_size(Some(rw), Some(rh));

        let attrs = Attrs::new().family(Family::Name(family)).weight(weight);
        let display = if !wrap {
            self.truncate_to_width(text, rw, family, size, weight)
        } else {
            text.to_string()
        };
        buffer.set_text(&display, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let run_count = buffer.layout_runs().count().max(1);
        let total_h = (run_count as f32) * line_h;
        let y_start = ry + ((rh - total_h) * 0.5).max(0.0);

        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let min_x = rx.floor() as i32;
        let max_x = (rx + rw).ceil() as i32;
        let min_y = ry.floor() as i32;
        let max_y = (ry + rh).ceil() as i32;
        let px_bytes = pixmap.data_mut();
        let c_color = CosmicColor::rgba(color.r, color.g, color.b, color.a);

        for run in buffer.layout_runs() {
            let x_offset = match align {
                TextAlign::Left => rx,
                TextAlign::Center => rx + ((rw - run.line_w) * 0.5).max(0.0),
            };
            let baseline_y = y_start + run.line_y;

            for glyph in run.glyphs {
                let phys = glyph.physical((x_offset, baseline_y), 1.0);
                self.swash_cache.with_pixels(
                    &mut self.font_system,
                    phys.cache_key,
                    c_color,
                    |gx, gy, gcol| {
                        let px = phys.x + gx;
                        let py = phys.y + gy;
                        if px < 0
                            || py < 0
                            || px >= pw
                            || py >= ph
                            || px < min_x
                            || px >= max_x
                            || py < min_y
                            || py >= max_y
                        {
                            return;
                        }
                        let a = gcol.a();
                        if a == 0 {
                            return;
                        }
                        let idx = ((py * pw + px) * 4) as usize;
                        blend_premul_pixel(
                            &mut px_bytes[idx..idx + 4],
                            gcol.r(),
                            gcol.g(),
                            gcol.b(),
                            a,
                        );
                    },
                );
            }
        }
    }

    fn truncate_to_width(
        &mut self,
        text: &str,
        max_w: f32,
        family: &str,
        size: f32,
        weight: Weight,
    ) -> String {
        if self.measure_text_width(text, family, size, weight) <= max_w {
            return text.to_string();
        }
        let mut chars: Vec<char> = text.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let candidate: String = chars.iter().collect::<String>() + "...";
            if self.measure_text_width(&candidate, family, size, weight) <= max_w {
                return candidate;
            }
        }
        String::new()
    }
}

#[derive(Clone, Copy)]
enum TextAlign {
    Left,
    Center,
}

fn draw_chrome_guides(pixmap: &mut Pixmap, theme: &ThemeConfig) {
    if theme.deck_style == DeckStyle::HairlineMatrix {
        let grid_col = mix_color(theme.canvas, theme.header_border, 0.85);
        // Left 3x2 bank internal hairlines
        stroke_line(pixmap, 108.0, 35.0, 108.0, 143.0, 1.0, grid_col);
        stroke_line(pixmap, 212.0, 35.0, 212.0, 143.0, 1.0, grid_col);
        stroke_line(pixmap, 8.0, 89.0, 312.0, 89.0, 1.0, grid_col);
        // Right 3x2 bank internal hairlines
        stroke_line(pixmap, 428.0, 35.0, 428.0, 143.0, 1.0, grid_col);
        stroke_line(pixmap, 532.0, 35.0, 532.0, 143.0, 1.0, grid_col);
        stroke_line(pixmap, 328.0, 89.0, 632.0, 89.0, 1.0, grid_col);
    }
    if theme.show_center_tick {
        stroke_line(
            pixmap,
            320.0,
            34.0,
            320.0,
            144.0,
            1.0,
            theme.header_border,
        );
    }
    if theme.show_bank_brackets {
        let col = mix_color(theme.header_border, theme.accent, 0.25);
        draw_bank_brackets(pixmap, 3.5, 30.5, 316.5, 147.0, col);
        draw_bank_brackets(pixmap, 323.5, 30.5, 636.5, 147.0, col);
    }
}

fn mix_color(a: RgbaColor, b: RgbaColor, t: f32) -> RgbaColor {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    RgbaColor::rgb(
        ((a.r as f32 * inv) + (b.r as f32 * t)).round() as u8,
        ((a.g as f32 * inv) + (b.g as f32 * t)).round() as u8,
        ((a.b as f32 * inv) + (b.b as f32 * t)).round() as u8,
    )
}

fn draw_bank_brackets(pixmap: &mut Pixmap, l: f32, t: f32, r: f32, b: f32, col: RgbaColor) {
    const ARM: f32 = 6.0;
    stroke_polyline(pixmap, &[(l + ARM, t), (l, t), (l, t + ARM)], 1.0, col);
    stroke_polyline(pixmap, &[(r - ARM, t), (r, t), (r, t + ARM)], 1.0, col);
    stroke_polyline(pixmap, &[(l + ARM, b), (l, b), (l, b - ARM)], 1.0, col);
    stroke_polyline(pixmap, &[(r - ARM, b), (r, b), (r, b - ARM)], 1.0, col);
}

pub fn recolor_icon(
    source: &DecodedRgba,
    stroke_target: RgbaColor,
    bright_bg: bool,
    bright_highlight: RgbaColor,
) -> DecodedRgba {
    let mut out = source.data.clone();
    for px in out.chunks_exact_mut(4) {
        let r = px[0];
        let g = px[1];
        let b = px[2];
        let a = px[3];
        if a == 0 {
            continue;
        }
        let max = r.max(g).max(b) as i32;
        let min = r.min(g).min(b) as i32;
        let diff = max - min;
        let lum = 0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64;

        if diff <= 30 {
            if !bright_bg {
                if lum < 155.0 {
                    let t = 1.0 - (lum / 155.0) * 0.28;
                    px[0] = clamp_u8(stroke_target.r as f64 * t);
                    px[1] = clamp_u8(stroke_target.g as f64 * t);
                    px[2] = clamp_u8(stroke_target.b as f64 * t);
                } else {
                    let shade = 44.0 + ((lum - 155.0) / 100.0) * 48.0;
                    px[0] = clamp_u8(shade);
                    px[1] = clamp_u8(shade + 6.0);
                    px[2] = clamp_u8(shade + 16.0);
                }
            } else if lum < 155.0 {
                let t = (lum / 155.0) * 0.24;
                px[0] = clamp_u8(stroke_target.r as f64 + (255.0 - stroke_target.r as f64) * t);
                px[1] = clamp_u8(stroke_target.g as f64 + (255.0 - stroke_target.g as f64) * t);
                px[2] = clamp_u8(stroke_target.b as f64 + (255.0 - stroke_target.b as f64) * t);
            } else {
                let t = 0.72 + ((lum - 155.0) / 100.0) * 0.28;
                px[0] = clamp_u8(bright_highlight.r as f64 * t);
                px[1] = clamp_u8(bright_highlight.g as f64 * t);
                px[2] = clamp_u8(bright_highlight.b as f64 * t);
            }
        } else if !bright_bg && lum < 75.0 {
            let boost = 75.0 / lum.max(1.0);
            px[0] = clamp_u8(r as f64 * boost);
            px[1] = clamp_u8(g as f64 * boost);
            px[2] = clamp_u8(b as f64 * boost);
        }
    }

    DecodedRgba {
        width: source.width,
        height: source.height,
        data: out,
    }
}

pub fn format_app_title(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return "SpaceMouse Enterprise".to_string();
    }
    if s.len() > 4 && s[s.len() - 4..].eq_ignore_ascii_case(".exe") {
        s.truncate(s.len() - 4);
    }
    let mut chars = s.chars();
    if let Some(first) = chars.next()
        && first.is_ascii_lowercase()
    {
        return first.to_ascii_uppercase().to_string() + chars.as_str();
    }
    s
}

/// Reusable scratch buffers for allocation-free 24-bpp Baseline & LZW TIFF encoding.
pub struct TiffEncoderScratch {
    rgb: Vec<u8>,
    slots_kv: Vec<u32>,
    slots_gen: Vec<u16>,
    gen_id: u16,
    lzw_out: Vec<u8>,
}

impl TiffEncoderScratch {
    const HASH_CAP: usize = 8192;
    const HASH_MASK: usize = Self::HASH_CAP - 1;

    pub fn new() -> Self {
        Self {
            rgb: Vec::new(),
            slots_kv: vec![0; Self::HASH_CAP],
            slots_gen: vec![0; Self::HASH_CAP],
            gen_id: 1,
            lzw_out: Vec::new(),
        }
    }
}

impl Default for TiffEncoderScratch {
    fn default() -> Self {
        Self::new()
    }
}

/// Encodes straight RGBA bytes (`width * height * 4`) into a 24-bpp Baseline TIFF
/// (`Format24bppRgb`, Compression=None(1) or LZW(5), 96 DPI), reusing scratch allocations.
pub fn encode_tiff_24bpp_into(
    rgba: &[u8],
    width: u32,
    height: u32,
    lzw: bool,
    scratch: &mut TiffEncoderScratch,
    out: &mut Vec<u8>,
) {
    let rgb_len = (width * height * 3) as usize;
    scratch.rgb.clear();
    if scratch.rgb.capacity() < rgb_len {
        scratch.rgb.reserve(rgb_len - scratch.rgb.capacity());
    }
    for px in rgba.chunks_exact(4) {
        scratch.rgb.push(px[0]);
        scratch.rgb.push(px[1]);
        scratch.rgb.push(px[2]);
    }
    if !lzw {
        write_baseline_tiff_24bpp_into(width, height, 1, &scratch.rgb, out);
        return;
    }
    lzw_encode_tiff_into(scratch);
    write_baseline_tiff_24bpp_into(width, height, 5, &scratch.lzw_out, out);
}

/// Encodes straight RGBA bytes (`width * height * 4`) into a 24-bpp Baseline TIFF
/// (`Format24bppRgb`, Compression=None(1) or LZW(5), 96 DPI).
pub fn encode_tiff_24bpp(rgba: &[u8], width: u32, height: u32, lzw: bool) -> Vec<u8> {
    let mut scratch = TiffEncoderScratch::new();
    let mut out = Vec::new();
    encode_tiff_24bpp_into(rgba, width, height, lzw, &mut scratch, &mut out);
    out
}

/// Encodes straight RGBA bytes (`width * height * 4`) into an uncompressed 24-bpp Baseline TIFF
/// (`Format24bppRgb`, Compression=None, 96 DPI), matching what 3DxService's `CWinUSBLCDMgr` pushes.
#[cfg_attr(not(test), allow(dead_code))]
pub fn encode_uncompressed_tiff_24bpp(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    encode_tiff_24bpp(rgba, width, height, false)
}

fn write_baseline_tiff_24bpp_into(
    width: u32,
    height: u32,
    compression: u32,
    strip_bytes: &[u8],
    out: &mut Vec<u8>,
) {
    let strip_byte_count = strip_bytes.len() as u32;
    const NUM_TAGS: u16 = 12;
    let ifd_offset: u32 = 8;
    let ifd_bytes: u32 = 2 + (NUM_TAGS as u32) * 12 + 4;
    let extras_offset: u32 = ifd_offset + ifd_bytes; // 8 + 150 = 158
    // Extras layout: BitsPerSample (6 bytes) + XRes (8 bytes) + YRes (8 bytes) = 22 bytes -> pixel_offset = 180
    let bps_offset = extras_offset;
    let xres_offset = extras_offset + 6;
    let yres_offset = extras_offset + 14;
    let pixel_offset = extras_offset + 22;

    out.clear();
    let needed = pixel_offset as usize + strip_bytes.len();
    if out.capacity() < needed {
        out.reserve(needed - out.capacity());
    }

    // TIFF Header (Little-Endian)
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&ifd_offset.to_le_bytes());

    // IFD0
    out.extend_from_slice(&NUM_TAGS.to_le_bytes());
    push_ifd_short(out, 256, 1, width); // ImageWidth
    push_ifd_short(out, 257, 1, height); // ImageLength
    push_ifd_entry(out, 258, 3, 3, bps_offset); // BitsPerSample (8,8,8)
    push_ifd_entry(out, 259, 3, 1, compression); // Compression = None(1) | LZW(5)
    push_ifd_entry(out, 262, 3, 1, 2); // PhotometricInterpretation = RGB
    push_ifd_entry(out, 273, 4, 1, pixel_offset); // StripOffsets
    push_ifd_entry(out, 277, 3, 1, 3); // SamplesPerPixel = 3
    push_ifd_entry(out, 278, 4, 1, height); // RowsPerStrip
    push_ifd_entry(out, 279, 4, 1, strip_byte_count); // StripByteCounts
    push_ifd_entry(out, 282, 5, 1, xres_offset); // XResolution
    push_ifd_entry(out, 283, 5, 1, yres_offset); // YResolution
    push_ifd_entry(out, 296, 3, 1, 2); // ResolutionUnit = Inch
    out.extend_from_slice(&0u32.to_le_bytes()); // Next IFD = 0

    // Extras
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&96u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&96u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());

    out.extend_from_slice(strip_bytes);
}

fn bump_lzw_gen(gen_id: &mut u16, slots_gen: &mut [u16]) {
    *gen_id = gen_id.wrapping_add(1);
    if *gen_id == 0 {
        slots_gen.fill(0);
        *gen_id = 1;
    }
}

/// TIFF 6.0 MSB-first LZW encoder (9..12-bit variable width with EarlyChange=1)
/// using a 48 KiB L1/L2-friendly hash table with O(1) generation-stamped resets.
fn lzw_encode_tiff_into(scratch: &mut TiffEncoderScratch) {
    const CLEAR: u16 = 256;
    const EOI: u16 = 257;
    const FIRST_FREE: u16 = 258;
    const MAX_CODE: u16 = 4094;

    let TiffEncoderScratch {
        rgb,
        slots_kv,
        slots_gen,
        gen_id,
        lzw_out,
    } = scratch;

    lzw_out.clear();
    let est = rgb.len() / 4;
    if lzw_out.capacity() < est {
        lzw_out.reserve(est - lzw_out.capacity());
    }
    bump_lzw_gen(gen_id, slots_gen);

    let mut bit_buf: u32 = 0;
    let mut bit_count: u8 = 0;

    let write_code = |code: u16, width: u8, buf: &mut u32, cnt: &mut u8, out: &mut Vec<u8>| {
        *buf = (*buf << width) | (code as u32);
        *cnt += width;
        while *cnt >= 8 {
            *cnt -= 8;
            out.push((*buf >> *cnt) as u8);
            *buf &= (1u32 << *cnt) - 1;
        }
    };

    let mut next_code = FIRST_FREE;
    let mut code_width: u8 = 9;

    write_code(CLEAR, code_width, &mut bit_buf, &mut bit_count, lzw_out);

    if rgb.is_empty() {
        write_code(EOI, code_width, &mut bit_buf, &mut bit_count, lzw_out);
        if bit_count > 0 {
            lzw_out.push((bit_buf << (8 - bit_count)) as u8);
        }
        return;
    }

    let mut prefix = rgb[0] as u16;
    for &b in &rgb[1..] {
        let key = ((prefix as u32) << 8) | (b as u32);
        let mut slot = ((key.wrapping_mul(0x9E37_79B1)) >> 19) as usize & TiffEncoderScratch::HASH_MASK;
        let mut matched: Option<u16> = None;
        loop {
            if slots_gen[slot] != *gen_id {
                slots_gen[slot] = *gen_id;
                slots_kv[slot] = (key << 12) | (next_code as u32);
                break;
            }
            let kv = slots_kv[slot];
            if (kv >> 12) == key {
                matched = Some((kv & 0x0FFF) as u16);
                break;
            }
            slot = (slot + 1) & TiffEncoderScratch::HASH_MASK;
        }

        if let Some(code) = matched {
            prefix = code;
        } else {
            write_code(prefix, code_width, &mut bit_buf, &mut bit_count, lzw_out);
            next_code += 1;

            if next_code == 512 {
                code_width = 10;
            } else if next_code == 1024 {
                code_width = 11;
            } else if next_code == 2048 {
                code_width = 12;
            } else if next_code >= MAX_CODE {
                write_code(CLEAR, code_width, &mut bit_buf, &mut bit_count, lzw_out);
                bump_lzw_gen(gen_id, slots_gen);
                next_code = FIRST_FREE;
                code_width = 9;
            }
            prefix = b as u16;
        }
    }

    write_code(prefix, code_width, &mut bit_buf, &mut bit_count, lzw_out);
    write_code(EOI, code_width, &mut bit_buf, &mut bit_count, lzw_out);
    if bit_count > 0 {
        lzw_out.push((bit_buf << (8 - bit_count)) as u8);
    }
}

fn push_ifd_short(out: &mut Vec<u8>, tag: u16, count: u32, value: u32) {
    push_ifd_entry(out, tag, 4, count, value);
}

fn push_ifd_entry(out: &mut Vec<u8>, tag: u16, field_type: u16, count: u32, value_or_offset: u32) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&field_type.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&value_or_offset.to_le_bytes());
}

fn clamp_u8(v: f64) -> u8 {
    v.clamp(0.0, 255.0) as u8
}

fn to_skia_color(c: RgbaColor) -> SkiaColor {
    SkiaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

fn unpremultiply_rgba(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a > 0 && a < 255 {
            let af = a as f32 / 255.0;
            px[0] = (px[0] as f32 / af).min(255.0) as u8;
            px[1] = (px[1] as f32 / af).min(255.0) as u8;
            px[2] = (px[2] as f32 / af).min(255.0) as u8;
        }
    }
}

fn blend_premul_pixel(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: u8) {
    let af = sa as f32 / 255.0;
    let inv = 1.0 - af;
    dst[0] = ((sr as f32 * af) + (dst[0] as f32 * inv)).min(255.0) as u8;
    dst[1] = ((sg as f32 * af) + (dst[1] as f32 * inv)).min(255.0) as u8;
    dst[2] = ((sb as f32 * af) + (dst[2] as f32 * inv)).min(255.0) as u8;
    dst[3] = (sa as f32 + dst[3] as f32 * inv).min(255.0) as u8;
}

fn blit_scaled_rgba(pixmap: &mut Pixmap, src: &DecodedRgba, x: f32, y: f32, dw: f32, dh: f32) {
    let target_w = dw.round().max(1.0) as u32;
    let target_h = dh.round().max(1.0) as u32;
    let Some(img) = ImageBuffer::<Rgba<u8>, _>::from_raw(src.width, src.height, src.data.clone())
    else {
        return;
    };
    let resized = if src.width != target_w || src.height != target_h {
        image::imageops::resize(&img, target_w, target_h, FilterType::CatmullRom)
    } else {
        img
    };

    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let ox = x.round() as i32;
    let oy = y.round() as i32;
    let dst = pixmap.data_mut();

    for sy in 0..target_h as i32 {
        let py = oy + sy;
        if py < 0 || py >= ph {
            continue;
        }
        for sx in 0..target_w as i32 {
            let px = ox + sx;
            if px < 0 || px >= pw {
                continue;
            }
            let sp = resized.get_pixel(sx as u32, sy as u32);
            if sp[3] == 0 {
                continue;
            }
            let idx = ((py * pw + px) * 4) as usize;
            blend_premul_pixel(&mut dst[idx..idx + 4], sp[0], sp[1], sp[2], sp[3]);
        }
    }
}

fn fill_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, c: RgbaColor) {
    if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
        let mut paint = Paint::default();
        paint.set_color(to_skia_color(c));
        paint.anti_alias = false;
        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, radius: f32, c: RgbaColor) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        fill_path(pixmap, &path, c);
    }
}

fn stroke_line(pixmap: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: RgbaColor) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(p) = pb.finish() {
        stroke_path(pixmap, &p, width, c);
    }
}

fn stroke_polyline(pixmap: &mut Pixmap, pts: &[(f32, f32)], width: f32, c: RgbaColor) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(px, py) in &pts[1..] {
        pb.line_to(px, py);
    }
    if let Some(p) = pb.finish() {
        stroke_path(pixmap, &p, width, c);
    }
}

fn fill_path(pixmap: &mut Pixmap, path: &Path, c: RgbaColor) {
    let mut paint = Paint::default();
    paint.set_color(to_skia_color(c));
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn fill_path_vertical_gradient(
    pixmap: &mut Pixmap,
    path: &Path,
    x: f32,
    y: f32,
    h: f32,
    top: RgbaColor,
    bot: RgbaColor,
) {
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + h),
        vec![
            GradientStop::new(0.0, to_skia_color(top)),
            GradientStop::new(1.0, to_skia_color(bot)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut paint = Paint::default();
        paint.shader = shader;
        paint.anti_alias = true;
        pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    } else {
        fill_path(pixmap, path, top);
    }
}

fn stroke_path(pixmap: &mut Pixmap, path: &Path, width: f32, c: RgbaColor) {
    let mut paint = Paint::default();
    paint.set_color(to_skia_color(c));
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Default::default()
    };
    pixmap.stroke_path(path, &paint, &stroke, Transform::identity(), None);
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let rad = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if rad <= 0.1 {
        return PathBuilder::from_rect(tiny_skia::Rect::from_xywh(x, y, w, h)?).into();
    }
    const K: f32 = 0.55228475;
    let c = rad * K;
    let mut pb = PathBuilder::new();
    pb.move_to(x + rad, y);
    pb.line_to(x + w - rad, y);
    pb.cubic_to(x + w - rad + c, y, x + w, y + rad - c, x + w, y + rad);
    pb.line_to(x + w, y + h - rad);
    pb.cubic_to(
        x + w,
        y + h - rad + c,
        x + w - rad + c,
        y + h,
        x + w - rad,
        y + h,
    );
    pb.line_to(x + rad, y + h);
    pb.cubic_to(x + rad - c, y + h, x, y + h - rad + c, x, y + h - rad);
    pb.line_to(x, y + rad);
    pb.cubic_to(x, y + rad - c, x + rad - c, y, x + rad, y);
    pb.close();
    pb.finish()
}

fn chamfer_rect_path(x: f32, y: f32, w: f32, h: f32, c: f32) -> Option<Path> {
    let ch = c.min(w * 0.4).min(h * 0.4).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + ch, y);
    pb.line_to(x + w - ch, y);
    pb.line_to(x + w, y + ch);
    pb.line_to(x + w, y + h - ch);
    pb.line_to(x + w - ch, y + h);
    pb.line_to(x + ch, y + h);
    pb.line_to(x, y + h - ch);
    pb.line_to(x, y + ch);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_exact_640x150_uncompressed_tiff() {
        let rgba = vec![0x20u8; (HUD_WIDTH * HUD_HEIGHT * 4) as usize];
        let tiff = encode_uncompressed_tiff_24bpp(&rgba, HUD_WIDTH, HUD_HEIGHT);
        assert_eq!(&tiff[0..4], b"II\x2A\x00");
        assert_eq!(tiff.len(), 180 + (640 * 150 * 3));
    }

    #[test]
    fn renderer_produces_nonzero_640x150_frame() {
        let mut renderer = HudRenderer::new();
        let state = HudState::default();
        let assets = CachedAppRenderAssets {
            display_title: "ZBrush".to_string(),
            app_icon: None,
            buttons: HashMap::new(),
        };
        let theme = ThemeConfig::default();
        let rgba = renderer.render_frame("test", &state, &assets, &theme, true);
        assert_eq!(rgba.len(), (640 * 150 * 4) as usize);
        assert!(rgba.iter().any(|&b| b != 0));
    }

    #[test]
    fn hairline_matrix_renders_distinct_from_keycaps() {
        let mut renderer = HudRenderer::new();
        let state = HudState::default();
        let mut buttons = HashMap::new();
        buttons.insert(
            "V3DK_1".to_string(),
            CachedButtonRender {
                label: "Undo".to_string(),
                normal_icon: None,
                pressed_icon: None,
            },
        );
        let assets = CachedAppRenderAssets {
            display_title: "ZBrush".to_string(),
            app_icon: None,
            buttons,
        };
        let studio = renderer.render_frame(
            "studio",
            &state,
            &assets,
            &ThemeConfig::from_preset(crate::theme::PresetId::Studio),
            true,
        );
        let monolith = renderer.render_frame(
            "monolith",
            &state,
            &assets,
            &ThemeConfig::from_preset(crate::theme::PresetId::Monolith),
            true,
        );
        assert_ne!(studio, monolith);
    }

    #[test]
    fn lzw_tiff_compresses_dark_hud_and_roundtrips() {
        let mut renderer = HudRenderer::new();
        let state = HudState::default();
        let assets = CachedAppRenderAssets {
            display_title: "ZBrush".to_string(),
            app_icon: None,
            buttons: HashMap::new(),
        };
        let theme = ThemeConfig::default();
        let rgba = renderer.render_frame("lzw", &state, &assets, &theme, true);
        let tiff = encode_tiff_24bpp(&rgba, HUD_WIDTH, HUD_HEIGHT, true);
        assert_eq!(&tiff[0..4], b"II\x2A\x00");
        assert!(
            tiff.len() < 60_000,
            "expected LZW dark HUD <60KB, got {}",
            tiff.len()
        );

        // Decode TIFF MSB-first LZW stream (EarlyChange=1) from offset 180
        let stream = &tiff[180..];
        let mut bit_pos = 0usize;
        let read_code = |pos: &mut usize, width: u8| -> u16 {
            let mut val = 0u32;
            for _ in 0..width {
                let byte = stream[*pos / 8];
                let bit = (byte >> (7 - (*pos % 8))) & 1;
                val = (val << 1) | bit as u32;
                *pos += 1;
            }
            val as u16
        };

        let mut dict: Vec<Vec<u8>> = Vec::with_capacity(4096);
        let mut width = 9u8;
        let mut decoded = Vec::with_capacity((HUD_WIDTH * HUD_HEIGHT * 3) as usize);
        let mut old: Option<Vec<u8>> = None;

        loop {
            let code = read_code(&mut bit_pos, width);
            if code == 257 {
                break;
            }
            if code == 256 {
                dict.clear();
                for b in 0u8..=255 {
                    dict.push(vec![b]);
                }
                dict.push(Vec::new()); // 256
                dict.push(Vec::new()); // 257
                width = 9;
                old = None;
                continue;
            }

            let entry = if (code as usize) < dict.len() {
                dict[code as usize].clone()
            } else {
                let mut e = old.as_ref().expect("prev code").clone();
                e.push(e[0]);
                e
            };
            decoded.extend_from_slice(&entry);

            if let Some(prev) = &old {
                let mut new_seq = prev.clone();
                new_seq.push(entry[0]);
                dict.push(new_seq);
                if dict.len() == 511 {
                    width = 10;
                } else if dict.len() == 1023 {
                    width = 11;
                } else if dict.len() == 2047 {
                    width = 12;
                }
            }
            old = Some(entry);
        }

        assert_eq!(decoded.len(), (HUD_WIDTH * HUD_HEIGHT * 3) as usize);
        for (i, px) in rgba.chunks_exact(4).enumerate() {
            assert_eq!(decoded[i * 3], px[0]);
            assert_eq!(decoded[i * 3 + 1], px[1]);
            assert_eq!(decoded[i * 3 + 2], px[2]);
        }
    }

    #[test]
    fn scratch_lzw_reuse_and_generation_wrap_match_exact() {
        let mut renderer = HudRenderer::new();
        let state = HudState::default();
        let assets = CachedAppRenderAssets {
            display_title: "ZBrush".to_string(),
            app_icon: None,
            buttons: HashMap::new(),
        };
        let rgba1 = renderer.render_frame(
            "g1",
            &state,
            &assets,
            &ThemeConfig::default(),
            true,
        );
        let rgba2 = renderer.render_frame(
            "g2",
            &state,
            &assets,
            &ThemeConfig::from_preset(crate::theme::PresetId::Avionics),
            true,
        );

        let mut scratch = TiffEncoderScratch::new();
        scratch.gen_id = u16::MAX - 1;
        let mut buf = Vec::new();
        for frame in [&rgba1, &rgba2, &rgba1, &rgba2] {
            encode_tiff_24bpp_into(frame, HUD_WIDTH, HUD_HEIGHT, true, &mut scratch, &mut buf);
            let fresh = encode_tiff_24bpp(frame, HUD_WIDTH, HUD_HEIGHT, true);
            assert_eq!(buf, fresh);
        }
        assert_ne!(scratch.gen_id, 0);
    }
}
