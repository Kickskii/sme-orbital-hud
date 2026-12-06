# Custom Themes

All presets and live overrides serialize to plain TOML in `%LOCALAPPDATA%\3Dconnexion\DarkMode\`:

- `state.toml` holds `active_preset`, `active_custom_name`, `startup_enabled`, `first_run_completed`, and your working `[theme]` table.
- `themes/*.toml` holds named custom themes saved from the preset rail or imported from disk.
- `theme.ini` (legacy v1 format) is migrated once automatically on first run if `state.toml` is missing.

Edit themes live in the desktop workbench (**Quick tune** adjusts the four core surfaces, deck layout, fonts, and flags; **All colors** exposes all 19 hex keys) or author a `.toml` file directly.

## Reference theme file

Exporting a custom theme produces a `NamedThemeFile` wrapper around `[theme]`. Passing a bare `[theme]` file without `name` also works on import, and any omitted keys fall back to `studio` defaults.

```toml
name = "Amber Lab"
base_preset = "studio"

[theme]
# Core surfaces and chrome
canvas = "#121110"
header = "#121110"              # When equal to canvas, draws a 1px inset rule (x = 8..632)
header_border = "#2c2824"       # Header rule, center bank divider, and matrix crosshairs
header_text = "#ece8e0"
accent = "#d97a2b"
tray_accent = "#d97a2b"

# Idle keycaps and empty slots ("keycaps" deck mode)
card_top = "#1b1917"
card_bottom = "#1b1917"
card_border = "#2f2b27"
card_empty = "#141312"
card_empty_border = "#211f1c"
text = "#dfd9cf"
icon_light = "#e5dfd5"          # Recolor target for dark monochrome icons on dark caps

# Active pressed state
card_pressed_top = "#d97a2b"
card_pressed_bottom = "#c26a24"
card_pressed_border = "#f0994e"
pressed_text = "#121110"
pressed_icon_light = "#121110"
pressed_is_bright = true        # Invert monochrome icon shading for light/vivid press fills
pressed_icon_highlight = "#fae8d4"

# Deck geometry, fonts, and axis flags
deck_style = "keycaps"          # "keycaps" | "hairline_matrix"
card_radius = 3.0               # 0.0..10.0 px (or chamfer cut length)
use_chamfer = false
borderless_cards = false
show_key_numbers = false
show_center_tick = true
show_bank_brackets = false
show_pid_badge = false
header_uppercase = false
header_font = "segoe_ui"        # "segoe_ui" | "consolas" | "bahnschrift"
filter_style = "micro_leds"     # "micro_leds" | "square_tags" | "chamfer_tags" | "letter_flags"
```

## Four preset starting points

<img src="screenshots/zbrush-pressed.png" width="480" alt="Studio Pro">

**`studio` (Studio Pro)** — `canvas #131417`, `card_top #1C1D21`, `card_border #2A2C33`, `accent #6391C6`, `card_pressed_top #E9E7E1` (`pressed_is_bright = true`), `deck_style = "keycaps"`, `filter_style = "letter_flags"`, `header_font = "segoe_ui"`.

<img src="screenshots/preset-instrument.png" width="480" alt="Tactile Instrument">

**`instrument` (Tactile Instrument)** — `canvas #101011`, `card_top #191817`, `card_border #2C2926`, `accent #E8522E`, `card_pressed_top #E8522E` (`pressed_is_bright = true`), `show_key_numbers = true`, `show_center_tick = true`, `header_font = "consolas"`.

<img src="screenshots/preset-avionics.png" width="480" alt="Avionics HUD">

**`avionics` (Avionics HUD)** — `canvas #090D13`, `card_top #0F1721`, `card_border #1D2D3F`, `accent #E6A22E`, `card_pressed_top #D9901C` -> `#C27B12`, `use_chamfer = true`, `show_bank_brackets = true`, `filter_style = "letter_flags"`, `header_font = "bahnschrift"`.

<img src="screenshots/preset-monolith.png" width="480" alt="Monolith OLED">

**`monolith` (Monolith OLED)** — `canvas #070709`, `header_border #1E2026`, `card_pressed_top #E8EAEF` (`pressed_is_bright = true`), `deck_style = "hairline_matrix"`, `borderless_cards = true`, `show_center_tick = true`, `filter_style = "letter_flags"`.

## Deck and typography rules

**`deck_style`** switches the structural renderer between `"keycaps"` (12 individual rounded or chamfered tiles) and `"hairline_matrix"` (open canvas split only by internal `1px` vertical and horizontal bank crosshairs; only pressed keys draw filled boxes).

**`header_font`** selects system font files directly from `%WINDIR%\Fonts`: `"segoe_ui"`, `"consolas"`, or `"bahnschrift"`.

**`filter_style`** chooses how `ROT`, `PAN`, and `DOM` axis locks render at top right: `"micro_leds"` (2.5px circular LEDs beside monospace text), `"square_tags"`, `"chamfer_tags"`, or `"letter_flags"` (`R P D`). All four derive dimmed inactive colors from your `header` and `header_border` tokens so custom palettes stay cohesive.

## Importing, exporting, and sharing

Use **Save** in the left library rail to store the active configuration into `themes/<slug>.toml`, **Export** in the top bar to save a standalone `.toml` anywhere on disk, and **Import** to load any `.toml` or legacy v1 `.ini` theme file.
