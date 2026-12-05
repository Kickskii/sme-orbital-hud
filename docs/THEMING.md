# Custom Theming Guide — SME Orbital HUD

SME Orbital HUD stores your active configuration and shareable custom themes as plain TOML files inside `%LOCALAPPDATA%\3Dconnexion\DarkMode\`.

You can edit themes visually inside the app's **Color Palette** and **Layout & Typography** tabs, or author and share `.toml` theme files directly.

---

## File Locations

| Path | Purpose |
| :--- | :--- |
| `%LOCALAPPDATA%\3Dconnexion\DarkMode\state.toml` | Active preset/custom selection, startup preference, first-run flag, and working `[theme]` overrides. Persisted automatically across restarts and reboots. |
| `%LOCALAPPDATA%\3Dconnexion\DarkMode\themes\*.toml` | Saved named custom themes created via **Save Custom Theme** or **File → Import Theme**. |
| `%LOCALAPPDATA%\3Dconnexion\DarkMode\theme.ini` | Legacy v1 config file. Automatically imported once on first launch if `state.toml` does not exist yet. |

---

## Built-In Presets

| ID | Display Name | Characteristics |
| :--- | :--- | :--- |
| `studio` | **Studio Pro** *(default)* | Matte charcoal (`#161619`), flat `1px`-bordered keycaps, steel-blue active state (`#3E6CA8`), compact `ROT`/`PAN`/`DOM` square tags. |
| `instrument` | **Tactile Instrument** | Carbon black (`#0A0A0C`), uppercase `Consolas` title, `01`–`12` key numbering, center divider line, micro-LED filter dots, vermilion (`#FF4D2E`) inverted press highlight. |
| `avionics` | **Avionics HUD** | Deep instrument black (`#05070A`), `Bahnschrift` title + `PID:C633` tag, 45° chamfered keycaps and tags, corner bank brackets, amber (`#F5A623`) active state. |
| `monolith` | **Monolith OLED** | Pure `#000000` canvas, borderless `#111216` pads, minimal `R P D` typographic flags, pure-white (`#F5F5F7`) inverted press fill. |

---

## Theme Schema (`NamedThemeFile`)

A standalone shareable `.toml` theme file looks like this:

```toml
name = "Amber Studio"
base_preset = "studio"

[theme]
canvas = "#141417"
header = "#1b1b20"
header_border = "#2c2c34"
header_text = "#ececef"
accent = "#e59819"
tray_accent = "#e59819"
card_top = "#202026"
card_bottom = "#202026"
card_border = "#32323b"
card_empty = "#17171b"
card_empty_border = "#23232a"
card_pressed_top = "#e59819"
card_pressed_bottom = "#c97e0d"
card_pressed_border = "#ffc04d"
text = "#d8d8df"
pressed_text = "#0a0a0c"
icon_light = "#dcdce3"
pressed_icon_light = "#0a0a0c"
pressed_is_bright = true
pressed_icon_highlight = "#fff0cf"
card_radius = 2.0
use_chamfer = false
borderless_cards = false
show_key_numbers = false
show_center_tick = false
show_bank_brackets = false
show_pid_badge = false
header_uppercase = false
header_font = "segoe_ui"
filter_style = "square_tags"
```

---

## Color Keys (`#RRGGBB` or `#AARRGGBB`)

| Key | Role |
| :--- | :--- |
| `canvas` | Main `640×150` LCD background fill behind keycaps. |
| `header` | Top `27px` header bar fill. |
| `header_border` | `1px` horizontal divider below the header bar. |
| `header_text` | Application title color in the header. |
| `accent` | Primary HUD accent (used by Micro-LED `ROT`, Avionics tags, etc.). |
| `tray_accent` | Accent stripe/active key color drawn on the Windows System Tray badge icon. |
| `card_top` / `card_bottom` | Top and bottom colors for populated keycaps. Set both equal for flat matte keycaps, or vary them for a vertical gradient. |
| `card_border` | `1px` border around populated keycaps (ignored when `borderless_cards = true`). |
| `card_empty` / `card_empty_border` | Fill and border for unassigned/empty key slots. |
| `card_pressed_top` / `card_pressed_bottom` | Fill colors when a physical key is pressed. |
| `card_pressed_border` | `1.4px` active border when pressed. |
| `text` / `pressed_text` | Keycap label text color in normal vs. pressed state. |
| `icon_light` | Target stroke tint when recoloring dark monochrome icons for dark keycaps. |
| `pressed_icon_light` | Target stroke color when a keycap is pressed. |
| `pressed_is_bright` | Set `true` if `card_pressed_top` is bright (e.g., `#FF4D2E` or `#F5F5F7`) so dark icon outlines stay dark and highlights map to `pressed_icon_highlight`. |
| `pressed_icon_highlight` | Interior highlight tint used on bright pressed keycaps (`pressed_is_bright = true`). |

---

## Layout, Typography & Indicator Keys

| Key | Type / Values | Description |
| :--- | :--- | :--- |
| `card_radius` | Float (`0.0` – `10.0`) | Keycap corner radius (or chamfer depth when `use_chamfer = true`). |
| `use_chamfer` | Boolean | Cuts 45° chamfered corners instead of rounded arcs. |
| `borderless_cards` | Boolean | Hides borders on unpressed & empty keypads. |
| `show_key_numbers` | Boolean | Draws `01`–`12` physical key index tags in keycap corners. |
| `show_center_tick` | Boolean | Draws a `1px` vertical divider between the left and right 6-key banks. |
| `show_bank_brackets` | Boolean | Draws Aerospace corner bracket ticks framing both 6-key banks. |
| `show_pid_badge` | Boolean | Shows a subtle `PID:C633` tag beside the application title. |
| `header_uppercase` | Boolean | Uppercases the active application name in the header. |
| `header_font` | `"segoe_ui"` \| `"consolas"` \| `"bahnschrift"` | Header font family loaded from `%WINDIR%\Fonts`. |
| `filter_style` | `"square_tags"` \| `"micro_leds"` \| `"chamfer_tags"` \| `"letter_flags"` | How `ROT`, `PAN`, and `DOM` axis filter states render in the top-right corner. |

---

## Sharing & Importing Themes

1. Design a look in the visual editor and click **Save Custom Theme** to store it under `themes/`.
2. Use **File → Export Active Theme (.toml)...** to save a portable `.toml` file anywhere.
3. Share that `.toml` file — anyone else can load it immediately via **File → Import Theme (.toml / .ini)...**.
4. Legacy `.ini` files from v1 are also supported via **File → Import Theme** and automatic first-run migration.
