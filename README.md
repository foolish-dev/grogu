# grogu

A standalone Rust binary that paints a coherent palette across the whole
desktop in one shot:

| target | what it writes |
| --- | --- |
| **[Noctalia shell](https://github.com/noctalia-dev/noctalia)** (v5) | writes the theme as the custom palette `~/.config/noctalia/palettes/Grogu.json` and has the running shell reload it. Select it once in Noctalia's config: `[theme]` `source = "custom"`, `custom_palette = "Grogu"`. |
| **[niri](https://github.com/YaLTeR/niri)** | writes `~/.config/niri/grogu.kdl`, an include-able snippet with focus-ring colours. niri live-reloads. |
| **[Hyprland](https://hypr.land)** | writes `~/.config/hypr/grogu.lua`, which sets the active border to the accent, and applies it to a running Hyprland through `hyprctl eval`. Needs Hyprland's Lua config (0.57 on); load it once with `pcall(require, "grogu")` after your own `hl.config`. Skipped where `~/.config/hypr` does not exist. |
| **[teleia](https://github.com/foolish-dev/teleia)** | sets the `theme` row in teleia's sqlite prefs store (plus the exact extracted palette as `grogu_palette` in extract mode). teleia picks it up on next launch, or on SIGUSR1 with `--reload`. |
| **vim / neovim** | drops `~/.vim/colors/grogu.vim` and/or `~/.config/nvim/colors/grogu.vim`. Activate with `:colorscheme grogu`. |
| **[kitty](https://sw.kovidgoyal.net/kitty/)** | writes `~/.config/kitty/grogu.conf`. Activate by adding `include grogu.conf` to `kitty.conf` once; reload with `--reload`, `kill -SIGUSR1 $(pgrep kitty)`, or kitty's default `Ctrl+Shift+F5`. |
| **[ghostty](https://ghostty.org)** | writes `~/.config/ghostty/themes/grogu`. Activate by adding `theme = grogu` to `~/.config/ghostty/config`; ghostty live-reloads on save. |
| **[tmux](https://github.com/tmux/tmux)** | writes `~/.config/tmux/grogu.conf` (panes, messages, full status bar). Activate with `source-file ~/.config/tmux/grogu.conf` as the last line of `tmux.conf`; `--reload` re-sources it on a running server. |
| **zsh / [fzf](https://github.com/junegunn/fzf)** | writes `~/.config/zsh/grogu.zsh`, which appends the palette to `FZF_DEFAULT_OPTS`. Source it last from `~/.zshrc`. |
| **[starship](https://starship.rs)** | copies `~/.config/starship.toml` to `~/.cache/grogu/starship.toml`, swapping the twelve thanatos palette hexes it recognises for the theme's; point `STARSHIP_CONFIG` at it. Skips when there is no `starship.toml`. |
| **[fuzzel](https://codeberg.org/dnkl/fuzzel)** | copies `~/.config/fuzzel/fuzzel.ini` to `~/.cache/grogu/fuzzel.ini` with the same hex swap; launch with `fuzzel --config` on it. Skips when there is no `fuzzel.ini`. |
| **[lazygit](https://github.com/jesseduffield/lazygit)** | writes a theme-only overlay, `~/.cache/grogu/lazygit.yml`; append it to `LG_CONFIG_FILE` after your own `config.yml`. |
| **[bat](https://github.com/sharkdp/bat) / [delta](https://github.com/dandavison/delta)** | writes `~/.config/bat/themes/grogu.tmTheme` and rebuilds bat's cache when the theme changed. Name `grogu` as the theme in bat and delta. |
| **[fastfetch](https://github.com/fastfetch-cli/fastfetch)** logo | recolours `~/.config/fastfetch/thanatos-torch-braille.txt` into `grogu-logo.txt` beside it. Skips when that source logo is absent. |
| **SDDM greeter** | with `--extract`, copies the wallpaper into the noctalia SDDM theme's `Assets/background.png` and patches the `m*` colour keys in its `theme.conf`, so the login screen mirrors the desktop. Skips quietly when the theme isn't installed, or when the files are read-only — a deliberately locked/pinned login screen is left untouched (no "fix the permissions" nag). |
| **keyboard backlight** | `asusctl aura effect static` on ASUS Aura keyboards. The Flow Z13's lightbar takes the same colour through `z13ctl`, where that is installed. In extract mode the LED takes the wallpaper's **main colour by area** (brightened for the keys); for a predefined or `--color` theme it takes the theme's accent. Skips when `asusctl`/`asusd` is unavailable. |
| **[btop](https://github.com/aristocratos/btop)** | writes `~/.config/btop/themes/grogu.theme` (surfaces, boxes and the meter/graph gradients) and selects it in `btop.conf` if present. |

Four themes ship: `tokyo-night`, `catppuccin`, `dracula`, and `thanatos`
(a fixed dark crimson). Pin any accent colour with `--color <hex>` (the
thanatos dark base, re-accented). Or extract a palette directly from the
current wallpaper (see "v2: wallpaper extraction" below).

```sh
cargo install --path .

grogu list                       # tokyo-night / catppuccin / dracula / thanatos
grogu paths                      # everywhere grogu reads or writes
grogu apply                      # defaults to teleia's stored theme pref
grogu apply --theme catppuccin
grogu apply --color '#3b82f6'    # fixed palette, pinned to any accent colour
grogu apply --no-vim --dry-run   # see what would change without touching files
grogu apply --no-kitty --no-ghostty  # skip the terminals
grogu apply --only sddm          # run just the named targets (repeatable)
grogu apply --reload             # also live-reload kitty, teleia and tmux

# v2: derive the whole palette from the current wallpaper
grogu apply --extract                              # asks the running Noctalia for its wallpaper
grogu apply --extract /path/to/wallpaper.jpg       # explicit path
grogu extract /path/to/wallpaper.jpg               # preview without writing
```

Every target has a `--no-<target>` flag to skip it, and `--only <target>`
runs nothing but the targets named (repeat it for several; it overrides any
`--no-*`). The names are `noctalia`, `niri`, `hypr`, `teleia`, `vim`, `kitty`,
`ghostty`, `tmux`, `zsh`, `sddm`, `kbd`, `starship`, `fuzzel`, `lazygit`,
`bat`, `fastfetch` and `btop`.

## v2: wallpaper extraction (pywal-style)

`grogu apply --extract` derives the full 16-colour palette from the
wallpaper itself instead of reading a predefined theme. The pipeline:

1. Load the image (PNG / JPEG / WebP / BMP via the `image` crate).
2. Resample to 256×256 for speed.
3. Convert to CIE Lab and run k-means clustering (k=16, three seeds,
   keep the lowest within-cluster variance).
4. Sort centroids by lightness; pin `bg` to the darkest cluster
   (clamped to L∈[6,16] so terminals stay readable on light wallpapers)
   and `fg` to the lightest (clamped to L∈[78,92]).
5. For each accent slot (red, orange, yellow, green, cyan, blue, purple,
   magenta), pick the cluster closest to the canonical hue (25°, 45°, 80°,
   130°, 180°, 230°, 290°, 330°), then pull its chroma toward the target hue when the
   wallpaper doesn't have that colour — otherwise monochromatic
   wallpapers would collapse half the accents into one shade.
6. Derive the bright accents (ANSI 9–14) from the normal ones by
   raising Lab lightness, hue and chroma untouched. (Predefined themes
   use their upstream's canonical bright values instead.)

7. Take the wallpaper's **main colour** — the coloured cluster with the
   largest area × chroma, ignoring near-grey and near-white ones — as the
   two colours that are shown outside a terminal. The **UI accent**
   (Noctalia's primary, the niri focus ring, Hyprland's border) keeps its
   hue and saturation with the brightness brought into a readable band.
   The **keyboard and lightbar** get the same hue at full brightness, so an
   LED shows the wallpaper's colour, not a paler one.

The extracted palette lands in every target:

- **Noctalia** — the same `palettes/Grogu.json` as predefined mode,
  filled with the extracted colours.
- **niri**, **kitty**, **ghostty**, **vim/neovim** — same renderers
  as predefined mode, just parameterised over the extracted palette.
- **teleia** — grogu writes the *nearest* predefined theme name
  (squared-distance on `bg + purple` in sRGB) as the fallback, plus the
  exact extracted palette as a `grogu_palette` JSON pref. teleia v0.2+
  reads the palette on SIGUSR1 (sent by `--reload`) and paints with the
  wallpaper-derived colours; older teleias just use the nearest theme.
- **keyboard backlight** — the LED takes the wallpaper's *main colour by
  area*: among the clusters that are actually colourful (not grey/black)
  and not near-white, the one maximising area × saturation. So the keys
  match the wallpaper's dominant colour (a green wallpaper lights them
  green) rather than a small vivid detail or a shared background — and
  wallpapers that differ only in a small logo over a shared background
  still come out distinct. The result is brightened so it reads vividly
  on the keys even when the wallpaper's colour is a dark mid-tone.

Wallpaper source resolution order:

1. Explicit path: `grogu apply --extract /path/to/img.jpg`
2. `$GROGU_WALLPAPER` env var (intended for hook invocations)
3. The running Noctalia, asked with `noctalia msg wallpaper-get`.

Preview without writing:

```sh
grogu extract /path/to/img.jpg
```

prints the extracted palette so you can sanity-check what `apply
--extract` will do.

## Hook it to Noctalia's wallpaper rotation

Noctalia v5 runs hooks from its config. Add one that runs after a wallpaper
change; Noctalia hands it the new wallpaper in `$NOCTALIA_WALLPAPER_PATH`:

```toml
# ~/.config/noctalia/config.toml
[hooks]
wallpaper_changed = 'grogu apply --extract="$NOCTALIA_WALLPAPER_PATH" --reload'
```

(Drop `--extract` if you'd rather lock to a predefined theme;
`--reload` makes running kitty/teleia/tmux repaint immediately.)

Now every wallpaper rotation re-paints the rest of the desktop. niri
picks up the new colours automatically (live reload), teleia uses the
updated theme on next launch, and the next time you open vim,
`colorscheme grogu` reflects the new palette.

If you'd rather drive it from the compositor instead, bind it:

```hyprland
bind = SUPER SHIFT, T, exec, grogu apply
```

```kdl
# niri
binds {
    Mod+Shift+T { spawn "grogu" "apply"; }
}
```

## How the niri include works

niri's `include` directive merges `layout { ... }` properties across
files (per its docs) and appends `window-rule` blocks. So `grogu.kdl`
sets the focus-ring colours without clobbering the rest of your layout
config:

```kdl
# ~/.config/niri/config.kdl — add once
include "grogu.kdl"
```

Subsequent `grogu apply` runs rewrite `grogu.kdl` only; niri live-reloads.

## How the Noctalia palette works

Noctalia v5 loads custom palettes from `palettes/<name>.json` in its config
directory, so grogu writes every theme — predefined or extracted — to
`palettes/Grogu.json`: Material-style `m*` colours plus a `terminal`
block, the same for both modes. The write is atomic, so the shell never
reads a half file.

Then, if Noctalia is running, grogu runs `noctalia msg config-reload`, which
re-resolves the theme from disk, and sets the theme mode (`--light`, or dark)
with `noctalia msg theme-mode-set` only when it differs, since that persists
into Noctalia's GUI state. Without a running shell the palette simply waits
on disk for its next start.

grogu never selects one of Noctalia's built-in palettes: in v5 that would
take a GUI-state override, which then outranks your own config file.

## How the teleia integration works

grogu opens teleia's sqlite store at
`$XDG_DATA_HOME/teleia/teleia.sqlite` (or `~/.local/share/teleia/teleia.sqlite`)
and does an `INSERT OR REPLACE INTO prefs (key, value) VALUES ('theme', ?)`.
This is the same row teleia's `/theme NAME` slash command writes — teleia
reads it on every launch. In extract mode grogu also writes the full
palette to the `grogu_palette` pref (cleared again in predefined mode);
see the extraction section above.

If teleia hasn't run on the machine, grogu skips this target with a note.

## Terminal reload behaviour

- **ghostty** live-reloads its config on save, so a `grogu apply` repaints open windows automatically.
- **kitty**, **teleia** and **tmux** don't auto-detect changes. Pass
  `--reload` and grogu handles them itself: SIGUSR1 to every running
  `kitty` and `teleia` process, and `tmux source-file` against a running
  tmux server. Without `--reload`, grogu only writes files — reload
  manually with `kill -SIGUSR1 $(pgrep kitty)` / kitty's default
  `Ctrl+Shift+F5`, or wait for the next launch.

## Env overrides

- `NOCTALIA_CONFIG_DIR` — Noctalia's config directory, where `palettes/Grogu.json` goes (default `~/.config/noctalia`)
- `GROGU_WALLPAPER` — wallpaper to extract from (beats asking Noctalia, loses to an explicit `--extract PATH`)
- `GROGU_SDDM_GREETER_BG` / `GROGU_SDDM_GREETER_CONF` — the SDDM greeter files to sync
- `XDG_CONFIG_HOME` / `XDG_DATA_HOME` — standard XDG overrides for niri / teleia paths

## License

MIT.
