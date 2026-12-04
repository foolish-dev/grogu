<div align="center">
<img src="assets/banner.png" alt="grogu — one palette across the whole desktop" width="820">
</div>

# grogu

Paint one palette across the whole Linux desktop, from a built-in theme, a single accent colour, or the current wallpaper.

[![ci](https://github.com/foolish-dev/grogu/actions/workflows/ci.yml/badge.svg)](https://github.com/foolish-dev/grogu/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

grogu is a single Rust binary. Each `grogu apply` writes matching colour files for the shell, the compositor, terminals, editors, CLI tools, the SDDM login screen and the ASUS keyboard backlight. It is built to run as a [Noctalia](https://github.com/noctalia-dev/noctalia) v5 `wallpaper_changed` hook, so every wallpaper change re-themes the desktop.

## Features

- Three palette sources: four built-in themes (`tokyo-night`, `catppuccin`, `dracula`, `thanatos`), a fixed palette re-accented with any colour (`--color`), or a palette extracted from a wallpaper (`--extract`).
- 17 targets, each skippable with `--no-<target>` or selectable with `--only <target>`.
- Wallpaper extraction with k-means in CIE Lab, clamped so terminal text keeps its contrast on any image.
- ASUS Aura keyboard colour through `asusctl`. The ROG Flow Z13 lightbar is coloured through `z13ctl` where installed.
- `--reload` repaints running kitty, teleia and tmux. `--dry-run` shows every write without making it.
- Best-effort targets: a missing app, config file or daemon is reported as a skip and does not abort the run.

## Install

```sh
cargo install --git https://github.com/foolish-dev/grogu
```

Or from a clone:

```sh
cargo install --path .
```

## Usage

```sh
grogu list                          # tokyo-night, catppuccin, dracula, thanatos
grogu paths                         # every path grogu reads or writes
grogu apply                         # theme from teleia's stored pref, else tokyo-night
grogu apply --theme thanatos        # a built-in theme (-t for short)
grogu apply --color '#3b82f6'       # thanatos dark base, re-accented with this colour
grogu apply --extract               # palette from the wallpaper Noctalia is showing
grogu apply --extract ~/wall.jpg    # palette from an explicit image
grogu apply --no-kitty --no-ghostty # skip targets
grogu apply --only sddm             # run only the named targets (repeatable)
grogu apply --extract --reload      # also live-reload kitty, teleia and tmux
grogu apply --dry-run               # print what would change, write nothing
grogu extract ~/wall.jpg            # print the extracted palette, write nothing
```

### `grogu apply` options

| Option | Effect |
| --- | --- |
| `-t`, `--theme <THEME>` | Built-in theme. Default: teleia's stored `theme` pref when it names a built-in theme, otherwise `tokyo-night`. |
| `--extract [<PATH>]` | Extract the palette from a wallpaper. Without a path, see [Wallpaper source](#wallpaper-source). |
| `--color <HEX>` | `#rrggbb` or `rrggbb`. The `thanatos` palette with this colour as the UI accent and keyboard colour. |
| `--no-<target>` | Skip one target. One flag per target name below. |
| `--only <TARGET>` | Run only the named targets. Repeatable. Overrides every `--no-*`. |
| `--reload` | After writing, send SIGUSR1 to every `kitty` and `teleia` process and run `tmux source-file` on a running tmux server. |
| `--light` | Set Noctalia's theme mode to light (default dark). |
| `--dry-run` | Print the planned writes and commands only. |

`--theme`, `--color` and `--extract` are mutually exclusive.

### Targets

Targets run in this order. Paths under `~/.config` follow `$XDG_CONFIG_HOME`, paths under `~/.cache` follow `$XDG_CACHE_HOME`.

| Name | What grogu does | How to use it |
| --- | --- | --- |
| `noctalia` | Writes `~/.config/noctalia/palettes/Grogu.json` atomically, then `noctalia msg config-reload` if the shell runs. Sets the theme mode only when it differs. | In Noctalia's config: `[theme]` `source = "custom"`, `custom_palette = "Grogu"`. |
| `niri` | Writes `~/.config/niri/grogu.kdl`: focus-ring colours and a window rule for the `telia-float` app-id. | `include "grogu.kdl"` in `config.kdl`. niri live-reloads. |
| `hypr` | Writes `~/.config/hypr/grogu.lua` setting the active border colour; sends the same statement to a running Hyprland with `hyprctl eval`. Skipped when `~/.config/hypr` does not exist. | Hyprland 0.57+ Lua config: `pcall(require, "grogu")` after your own `hl.config`. |
| `teleia` | Sets the `theme` row in teleia's sqlite prefs. With `--extract` or `--color` it sets `theme = grogu` and writes the full palette to `grogu_palette`; with a built-in theme it clears `grogu_palette`. Skipped if teleia has never run. | teleia reads it at launch, or on SIGUSR1 (`--reload`). |
| `vim` | Writes `grogu.vim` into `~/.vim/colors` and/or `~/.config/nvim/colors`, for whichever editor directory exists; creates the nvim one if neither does. | `:colorscheme grogu` |
| `kitty` | Writes `~/.config/kitty/grogu.conf`. | `include grogu.conf` in `kitty.conf`. |
| `ghostty` | Writes `~/.config/ghostty/themes/grogu`. | `theme = grogu` in ghostty's config. |
| `tmux` | Writes `~/.config/tmux/grogu.conf`. | `source-file ~/.config/tmux/grogu.conf` last in `tmux.conf`. |
| `zsh` | Writes `~/.config/zsh/grogu.zsh`, which appends fzf `--color` options to `FZF_DEFAULT_OPTS`. | Source it last from `~/.zshrc`. |
| `sddm` | Patches the `m*` colour keys in `/usr/share/sddm/themes/noctalia/theme.conf`; with `--extract`, also copies the wallpaper to `Assets/background.png`. Skipped if the theme is absent or the files are read-only. | A read-only greeter is left alone on purpose. |
| `kbd` | `asusctl aura effect static -c <hex>` for the keyboard and the `lightbar-left`/`lightbar-right` zones, then `z13ctl --device lightbar apply --mode static --color <hex>`. Unsupported zones and missing tools are skips. | ASUS laptops with `asusd`; `z13ctl` for the Flow Z13 lightbar. |
| `starship` | Copies `~/.config/starship.toml` to `~/.cache/grogu/starship.toml`, swapping the twelve thanatos palette hexes it recognises. Skipped without a source file. | `STARSHIP_CONFIG=~/.cache/grogu/starship.toml` |
| `fuzzel` | Same hex swap from `~/.config/fuzzel/fuzzel.ini` to `~/.cache/grogu/fuzzel.ini`. | `fuzzel --config ~/.cache/grogu/fuzzel.ini` |
| `lazygit` | Writes a theme-only overlay, `~/.cache/grogu/lazygit.yml`. | Append it to `LG_CONFIG_FILE` after your `config.yml`. |
| `bat` | Writes `~/.config/bat/themes/grogu.tmTheme` and runs `bat cache --build` when it changed. | Use theme `grogu` in bat and delta. |
| `fastfetch` | Re-hues `~/.config/fastfetch/thanatos-torch-braille.txt` into `grogu-logo.txt` beside it. Skipped without the source logo. | Point fastfetch's logo at `grogu-logo.txt`. |
| `btop` | Writes `~/.config/btop/themes/grogu.theme` and sets `color_theme = "grogu"` in `btop.conf` if that file exists. | |

### Keyboard and accent colours

- Built-in themes: the keyboard takes the theme's UI accent (`thanatos` is crimson `#b01624`).
- `--color`: the keyboard and UI accent take your colour.
- `--extract`: grogu picks the wallpaper's main colour, the coloured cluster with the largest area times chroma, ignoring near-grey and near-white clusters. The UI accent (Noctalia primary, niri ring, Hyprland border) keeps its hue with brightness held in a readable band. The keyboard gets the same hue at full brightness.

## Wallpaper source

For `apply --extract` and `extract`, the image is resolved in this order:

1. An explicit path.
2. `$GROGU_WALLPAPER`, if that file exists.
3. `noctalia msg wallpaper-get` from the running Noctalia.

## Noctalia hook

Run grogu from Noctalia v5's `[hooks]` table:

```toml
# ~/.config/noctalia/config.toml
[hooks]
wallpaper_changed = 'grogu apply --extract --reload'
```

`--extract` without a path asks Noctalia which wallpaper is showing. Use `--theme` or `--color` instead to keep a fixed palette.

## How extraction works

1. Load the image (PNG, JPEG, WebP or BMP) and thumbnail it to at most 256x256.
2. Convert to CIE Lab and run k-means (k=16) with three seeds, keeping the lowest-variance result.
3. Sort clusters by lightness. `bg` is the darkest, clamped to L 6-14. `fg` is the lightest, clamped to L 84-95.
4. For each accent slot (red 25°, orange 45°, yellow 80°, green 130°, cyan 180°, blue 230°, purple 290°, magenta 330°) take the mid-lightness cluster nearest that hue. Pull it toward the target hue when the wallpaper lacks it, and lift its chroma to a floor so no accent turns grey.
5. Bright ANSI colours are the accents with Lab lightness raised by 12 (capped at 87).
6. Pick the main colour for the UI accent and keyboard as described above.

## Configuration

grogu has no config file. Environment overrides:

| Variable | Effect |
| --- | --- |
| `GROGU_WALLPAPER` | Wallpaper for `--extract` without a path. |
| `NOCTALIA_CONFIG_DIR` | Noctalia config directory (default `~/.config/noctalia`). |
| `GROGU_SDDM_GREETER_BG` | Greeter background (default `/usr/share/sddm/themes/noctalia/Assets/background.png`). |
| `GROGU_SDDM_GREETER_CONF` | Greeter `theme.conf` (default `/usr/share/sddm/themes/noctalia/theme.conf`). |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` | Standard base directories. teleia's database is `$XDG_DATA_HOME/teleia/teleia.sqlite`. |

## Development

As CI runs it:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

All code is in `src/main.rs`.

## License

MIT. See [LICENSE](LICENSE).
