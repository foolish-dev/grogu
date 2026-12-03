//! grogu — paint the desktop theme.
//!
//! Single binary. Given a theme slug (tokyo-night | catppuccin | dracula)
//! or `--from-teleia` (reads teleia's stored theme pref), grogu writes a
//! consistent palette across these targets:
//!
//! - **Noctalia shell (v5)** — writes the theme as the custom palette
//!   `~/.config/noctalia/palettes/Grogu.json`, which its config selects
//!   with `[theme] source = "custom"` + `custom_palette = "Grogu"`,
//!   then has the running shell reload it.
//! - **niri** — writes `~/.config/niri/grogu.kdl`, an include-able KDL
//!   snippet with focus-ring colours. niri live-reloads on save.
//! - **Hyprland** — writes `~/.config/hypr/grogu.lua`, which sets the active
//!   border colour, and applies it to a running Hyprland at once.
//! - **teleia** — writes the `theme` pref straight into teleia's sqlite
//!   store. teleia's `/theme` slash command picks it up on next launch.
//! - **vim / neovim** — emits a colorscheme to `~/.vim/colors/grogu.vim`
//!   and / or `~/.config/nvim/colors/grogu.vim`, whichever directory
//!   exists. Activate with `:colorscheme grogu`.
//! - **kitty / ghostty / tmux / zsh** — terminal palette fragments under
//!   `~/.config/{kitty,ghostty/themes,tmux,zsh}/grogu.*`.
//! - **SDDM greeter** — copies the wallpaper into the noctalia
//!   greeter's `Assets/background.png` (when `--extract` is set) and
//!   patches the `m*` colour keys in `theme.conf` so the login screen
//!   mirrors the desktop palette.
//! - **Keyboard backlight** — `asusctl aura effect static -c <hex>`
//!   to match the primary accent on ASUS Aura keyboards.
//!
//! Designed to run as a Noctalia post-wallpaper-change hook (see
//! README): when the wallpaper rotates, grogu repaints the system.

use anyhow::{anyhow, Context, Result};
use clap::{Parser, Subcommand};
use rusqlite::{params, Connection};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Palette for one theme. Hex strings, lowercase, with leading `#`.
/// Values lifted from the canonical theme definitions (Tokyo Night,
/// Catppuccin Mocha, Dracula) so the desktop reads identically to a
/// terminal running the same scheme.
#[derive(Clone)]
struct Theme {
    slug: String,
    /// True if this palette was extracted from a wallpaper. teleia falls
    /// back to the nearest predefined theme's name in this mode.
    extracted: bool,
    /// The keyboard colour: the wallpaper's most *saturated* k-means cluster
    /// (its most vivid real colour), clamped bright + vivid for an LED
    /// backlight. Chosen over the most-populous cluster — which is usually a
    /// shared background and so identical across variants of a wallpaper — and
    /// over the hue-normalised accents, which look alike across a palette.
    /// Empty for predefined themes, where the keyboard falls back to the most
    /// vivid accent.
    dominant: String,
    bg: String,
    bg_hl: String,
    fg: String,
    /// ANSI color8 / "bright black" / comments — softer than `black`.
    dim: String,
    /// ANSI color0 — the darkest neutral. Distinct from `bg` (a bit
    /// darker) and from `dim` (a bit darker still).
    black: String,
    /// ANSI color7 — "white" cell, slightly muted vs. `fg`.
    light_fg: String,
    red: String,
    green: String,
    yellow: String,
    blue: String,
    purple: String,
    cyan: String,
    /// Supplementary accents with no ANSI slot: `orange` fills the red→yellow
    /// gap on the hue wheel (~45°), `magenta` the purple→red gap (~330°).
    /// Consumed by the vim/nvim colorscheme and the `extract` preview; the
    /// 16-colour terminals keep their fixed ANSI set.
    orange: String,
    magenta: String,
    /// ANSI bright accents (colors 9–14). Canonical values where the
    /// upstream theme defines them (Tokyo Night, Dracula); identical to
    /// the normal accents where it doesn't (Catppuccin). In extract
    /// mode, derived from the accents by raising Lab lightness.
    bright_red: String,
    bright_green: String,
    bright_yellow: String,
    bright_blue: String,
    bright_purple: String,
    bright_cyan: String,
    /// The UI primary accent — the one colour the desktop chrome leans on
    /// (Noctalia's `mPrimary`). For the predefined and extracted palettes it
    /// equals `blue`, so their look is unchanged; the `thanatos` theme sets it
    /// to the fixed crimson so the chrome stays crimson while the ANSI slots
    /// (`blue` et al.) keep their own hues and terminals stay readable.
    accent: String,
}

fn predefined_themes() -> Vec<Theme> {
    vec![
        Theme {
            slug: "tokyo-night".into(),
            extracted: false,
            dominant: String::new(),
            bg: "#1a1b26".into(),
            bg_hl: "#283457".into(),
            fg: "#c0caf5".into(),
            dim: "#414868".into(),
            black: "#15161e".into(),
            light_fg: "#a9b1d6".into(),
            red: "#f7768e".into(),
            green: "#9ece6a".into(),
            yellow: "#e0af68".into(),
            blue: "#7aa2f7".into(),
            purple: "#bb9af7".into(),
            cyan: "#7dcfff".into(),
            orange: "#ff9e64".into(),
            magenta: "#ff007c".into(),
            bright_red: "#ff899d".into(),
            bright_green: "#9fe044".into(),
            bright_yellow: "#faba4a".into(),
            bright_blue: "#8db0ff".into(),
            bright_purple: "#c7a9ff".into(),
            bright_cyan: "#a4daff".into(),
            accent: "#7aa2f7".into(),
        },
        Theme {
            slug: "catppuccin".into(),
            extracted: false,
            dominant: String::new(),
            bg: "#1e1e2e".into(),
            bg_hl: "#313244".into(),
            fg: "#cdd6f4".into(),
            dim: "#6c7086".into(),
            black: "#45475a".into(),
            light_fg: "#bac2de".into(),
            red: "#f38ba8".into(),
            green: "#a6e3a1".into(),
            yellow: "#f9e2af".into(),
            blue: "#89b4fa".into(),
            purple: "#cba6f7".into(),
            cyan: "#94e2d5".into(),
            orange: "#fab387".into(),
            magenta: "#f5c2e7".into(),
            // Catppuccin's kitty theme keeps bright == normal.
            bright_red: "#f38ba8".into(),
            bright_green: "#a6e3a1".into(),
            bright_yellow: "#f9e2af".into(),
            bright_blue: "#89b4fa".into(),
            bright_purple: "#cba6f7".into(),
            bright_cyan: "#94e2d5".into(),
            accent: "#89b4fa".into(),
        },
        Theme {
            slug: "dracula".into(),
            extracted: false,
            dominant: String::new(),
            bg: "#282a36".into(),
            bg_hl: "#44475a".into(),
            fg: "#f8f8f2".into(),
            dim: "#6272a4".into(),
            black: "#21222c".into(),
            light_fg: "#f8f8f2".into(),
            red: "#ff5555".into(),
            green: "#50fa7b".into(),
            yellow: "#f1fa8c".into(),
            blue: "#8be9fd".into(),
            purple: "#bd93f9".into(),
            cyan: "#8be9fd".into(),
            orange: "#ffb86c".into(),
            magenta: "#ff79c6".into(),
            // Brights of the roles as mapped above (blue role = #8be9fd,
            // so its bright is Dracula's bright cyan).
            bright_red: "#ff6e6e".into(),
            bright_green: "#69ff94".into(),
            bright_yellow: "#ffffa5".into(),
            bright_blue: "#a4ffff".into(),
            bright_purple: "#d6acff".into(),
            bright_cyan: "#a4ffff".into(),
            accent: "#8be9fd".into(),
        },
        Theme {
            slug: "thanatos".into(),
            extracted: false,
            dominant: String::new(),
            // Dark, faintly warm base; bg_hl is the same muted crimson the niri
            // focus-ring uses for its inactive colour, tying the whole desktop
            // together.
            bg: "#1a1419".into(),
            bg_hl: "#3a2328".into(),
            fg: "#e3d9dc".into(),
            dim: "#6b5560".into(),
            black: "#120f14".into(),
            light_fg: "#cdbfc5".into(),
            // Crimson is the ANSI red and the brand colour; the other slots stay
            // distinct so terminals and syntax highlighting remain readable.
            red: "#b01624".into(),
            green: "#6a9e5a".into(),
            yellow: "#c9a94e".into(),
            blue: "#5a7fb0".into(),
            purple: "#9a6ab0".into(),
            cyan: "#5aa0a0".into(),
            orange: "#d0633a".into(),
            magenta: "#c23a5a".into(),
            bright_red: "#e03549".into(),
            bright_green: "#83c06f".into(),
            bright_yellow: "#e0c066".into(),
            bright_blue: "#7a9fd0".into(),
            bright_purple: "#b98ad0".into(),
            bright_cyan: "#78c0c0".into(),
            // The fixed thanatos crimson: the desktop chrome (Noctalia primary,
            // etc.) stays crimson regardless of the ANSI slots above.
            accent: "#b01624".into(),
        },
    ]
}

/// Normalise a user colour to `#rrggbb` lowercase, erroring on anything else.
fn parse_hex_color(s: &str) -> Result<String> {
    let h = s.trim().trim_start_matches('#').to_ascii_lowercase();
    if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(format!("#{h}"))
    } else {
        Err(anyhow!(
            "--color expects a 6-digit hex like '#b01624' or 'b01624', got '{s}'"
        ))
    }
}

/// A fixed theme accented with an arbitrary colour: the `thanatos` dark base and
/// its readable ANSI palette, with the UI accent (Noctalia primary, the SDDM
/// greeter) and the keyboard colour set to `hex`. `extracted` is set so teleia
/// receives the full palette — there is no bundled theme by this name.
fn theme_from_color(hex: &str) -> Result<Theme> {
    let accent = parse_hex_color(hex)?;
    let mut t = find_predefined("thanatos").expect("the thanatos theme is built in");
    t.slug = "color".into();
    t.extracted = true;
    t.dominant = accent.clone();
    t.accent = accent;
    Ok(t)
}

fn find_predefined(slug: &str) -> Option<Theme> {
    predefined_themes().into_iter().find(|t| t.slug == slug)
}

#[derive(Parser)]
#[command(
    name = "grogu",
    version,
    about = "Paint Noctalia + niri + teleia + vim with one theme",
    long_about = "grogu propagates a Tokyo Night / Catppuccin / Dracula / thanatos (fixed crimson) palette across the desktop. \
Designed to run as a Noctalia post-wallpaper-change hook so the system re-themes on every wallpaper rotation."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Write theme files for every target.
    Apply {
        /// Theme slug (tokyo-night, catppuccin, dracula, thanatos).
        /// Default: read from teleia's prefs, or fall back to tokyo-night.
        /// Cannot be combined with --extract or --color.
        #[arg(long, short, conflicts_with = "extract")]
        theme: Option<String>,
        /// Extract the palette from a wallpaper image instead of using
        /// a predefined theme. Pass a path explicitly, or omit the value
        /// to ask the running Noctalia (`noctalia msg wallpaper-get`).
        /// Honours $GROGU_WALLPAPER.
        #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "")]
        extract: Option<String>,
        /// Pin every target to a fixed palette accented with this colour
        /// (`#rrggbb` or `rrggbb`): the thanatos dark base re-accented, so the
        /// Noctalia bar, SDDM greeter and keyboard take your colour while the
        /// terminals stay readable. Cannot be combined with --theme or --extract.
        #[arg(
            long,
            value_name = "HEX",
            conflicts_with = "extract",
            conflicts_with = "theme"
        )]
        color: Option<String>,
        /// Skip Noctalia.
        #[arg(long)]
        no_noctalia: bool,
        /// Skip niri.
        #[arg(long)]
        no_niri: bool,
        /// Skip teleia.
        #[arg(long)]
        no_teleia: bool,
        /// Skip vim / neovim.
        #[arg(long)]
        no_vim: bool,
        /// Skip kitty.
        #[arg(long)]
        no_kitty: bool,
        /// Skip ghostty.
        #[arg(long)]
        no_ghostty: bool,
        /// Skip tmux.
        #[arg(long)]
        no_tmux: bool,
        /// Skip zsh (the fzf palette export).
        #[arg(long)]
        no_zsh: bool,
        /// Skip the SDDM greeter background sync.
        #[arg(long)]
        no_sddm: bool,
        /// Skip the keyboard backlight (asusctl aura) sync.
        #[arg(long)]
        no_kbd: bool,
        /// Skip starship (recolours the prompt into ~/.cache/grogu/starship.toml).
        #[arg(long)]
        no_starship: bool,
        /// Skip fuzzel (recolours the launcher into ~/.cache/grogu/fuzzel.ini).
        #[arg(long)]
        no_fuzzel: bool,
        /// Skip lazygit (theme overlay at ~/.cache/grogu/lazygit.yml).
        #[arg(long)]
        no_lazygit: bool,
        /// Skip bat/delta (the grogu.tmTheme syntax theme + cache rebuild).
        #[arg(long)]
        no_bat: bool,
        /// Skip fastfetch (recolour the torch logo to the wallpaper's hue).
        #[arg(long)]
        no_fastfetch: bool,
        /// Skip btop (theme at ~/.config/btop/themes/grogu.theme).
        #[arg(long)]
        no_btop: bool,
        /// Skip Hyprland (the active border colour, ~/.config/hypr/grogu.lua).
        #[arg(long)]
        no_hypr: bool,
        /// Run ONLY these targets, by the same names as --no-* (noctalia, niri, hypr,
        /// teleia, vim, kitty, ghostty, tmux, zsh, sddm, kbd, starship, fuzzel,
        /// lazygit, bat, fastfetch, btop). Repeatable; when set it is a whitelist and every
        /// --no-* is moot. e.g. `--only sddm` rethemes just the login screen.
        #[arg(long, value_name = "TARGET")]
        only: Vec<String>,
        /// After writing every target, also live-reload running apps:
        /// SIGUSR1 to kitty + teleia, and `tmux source-file` for any
        /// running tmux server. Designed for Noctalia's
        /// wallpaper_changed hook so Meta+W repaints the whole desktop in
        /// one Rust call — no shell glue.
        #[arg(long)]
        reload: bool,
        /// Switch Noctalia's theme mode, which apps follow, to light.
        #[arg(long)]
        light: bool,
        /// Print what would change without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// List known theme slugs.
    List,
    /// Show every path grogu reads or writes.
    Paths,
    /// Extract a palette from a wallpaper image and print it (no writes).
    /// Useful for previewing what `apply --extract` would produce.
    Extract {
        /// Wallpaper image path. Defaults to Noctalia's current wallpaper.
        path: Option<String>,
    },
}

/// Every target `apply` can write, in dispatch order. The source of truth for
/// `--only`: its validation list and the skip flags derived from it.
const TARGETS: [&str; 17] = [
    "noctalia",
    "niri",
    "hypr",
    "teleia",
    "vim",
    "kitty",
    "ghostty",
    "tmux",
    "zsh",
    "sddm",
    "kbd",
    "starship",
    "fuzzel",
    "lazygit",
    "bat",
    "fastfetch",
    "btop",
];

/// Whether `target` is skipped this run. With no `--only` it is the target's
/// own `--no-*`. With `--only` set it is a whitelist: everything not named is
/// skipped and the `--no-*` flags are moot — so `--only sddm` rethemes just the
/// login screen.
fn skip_target(only: &[String], target: &str, no_flag: bool) -> bool {
    if only.is_empty() {
        no_flag
    } else {
        !only.iter().any(|o| o == target)
    }
}

fn main() -> Result<()> {
    // Rust ignores SIGPIPE, so `grogu apply | head` would panic on the first
    // print after the reader left. Die quietly like other command-line tools.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::List => {
            for t in predefined_themes() {
                println!("{}", t.slug);
            }
        }
        Cmd::Extract { path } => {
            let wallpaper = resolve_wallpaper(path.as_deref())?;
            let theme = extract_palette(&wallpaper)?;
            println!("wallpaper: {}", wallpaper.display());
            print_theme(&theme);
        }
        Cmd::Paths => {
            println!("teleia sqlite     : {}", teleia_db_path()?.display());
            println!("noctalia palette  : {}", noctalia_palette_path()?.display());
            println!("niri snippet      : {}", niri_snippet_path()?.display());
            println!("hyprland snippet  : {}", hypr_snippet_path()?.display());
            for p in vim_colorscheme_paths()? {
                println!("vim colorscheme   : {}", p.display());
            }
            println!("kitty conf        : {}", kitty_path()?.display());
            println!("ghostty theme     : {}", ghostty_path()?.display());
            println!("tmux fragment     : {}", tmux_path()?.display());
            println!("zsh fragment      : {}", zsh_path()?.display());
            println!("sddm greeter bg   : {}", sddm_greeter_bg_path().display());
            println!("sddm greeter conf : {}", sddm_greeter_conf_path().display());
            let cache = grogu_cache_dir()?;
            println!(
                "starship config   : {}",
                cache.join("starship.toml").display()
            );
            println!("fuzzel config     : {}", cache.join("fuzzel.ini").display());
            println!(
                "lazygit overlay   : {}",
                cache.join("lazygit.yml").display()
            );
            println!("bat/delta theme   : {}", bat_theme_path()?.display());
            println!(
                "fastfetch logo    : {}",
                xdg_config()?.join("fastfetch/grogu-logo.txt").display()
            );
            println!("btop theme        : {}", btop_theme_path()?.display());
        }
        Cmd::Apply {
            theme,
            extract,
            color,
            no_noctalia,
            no_niri,
            no_teleia,
            no_vim,
            no_kitty,
            no_ghostty,
            no_tmux,
            no_zsh,
            no_sddm,
            no_kbd,
            no_starship,
            no_fuzzel,
            no_lazygit,
            no_bat,
            no_fastfetch,
            no_btop,
            no_hypr,
            only,
            reload,
            light,
            dry_run,
        } => {
            if let Some(bad) = only.iter().find(|t| !TARGETS.contains(&t.as_str())) {
                return Err(anyhow!(
                    "unknown --only target '{bad}' — known: {}",
                    TARGETS.join(", ")
                ));
            }
            // --only is a whitelist: re-derive each skip flag so the dispatch
            // below is untouched and --only cleanly overrides any --no-*.
            let no_noctalia = skip_target(&only, "noctalia", no_noctalia);
            let no_niri = skip_target(&only, "niri", no_niri);
            let no_teleia = skip_target(&only, "teleia", no_teleia);
            let no_vim = skip_target(&only, "vim", no_vim);
            let no_kitty = skip_target(&only, "kitty", no_kitty);
            let no_ghostty = skip_target(&only, "ghostty", no_ghostty);
            let no_tmux = skip_target(&only, "tmux", no_tmux);
            let no_zsh = skip_target(&only, "zsh", no_zsh);
            let no_sddm = skip_target(&only, "sddm", no_sddm);
            let no_kbd = skip_target(&only, "kbd", no_kbd);
            let no_starship = skip_target(&only, "starship", no_starship);
            let no_fuzzel = skip_target(&only, "fuzzel", no_fuzzel);
            let no_lazygit = skip_target(&only, "lazygit", no_lazygit);
            let no_bat = skip_target(&only, "bat", no_bat);
            let no_fastfetch = skip_target(&only, "fastfetch", no_fastfetch);
            let no_btop = skip_target(&only, "btop", no_btop);
            let no_hypr = skip_target(&only, "hypr", no_hypr);
            let (theme, wallpaper) = if let Some(hex) = color {
                // A fixed palette accented with an arbitrary colour. clap
                // already rejects combining it with --extract or --theme.
                (theme_from_color(&hex)?, None)
            } else {
                match extract {
                    Some(p) => {
                        let path = if p.is_empty() { None } else { Some(p.as_str()) };
                        let wallpaper = resolve_wallpaper(path)?;
                        println!("extracting palette from: {}", wallpaper.display());
                        let t = extract_palette(&wallpaper)?;
                        (t, Some(wallpaper))
                    }
                    None => {
                        let slug = match theme {
                            Some(t) => t,
                            // teleia's own theme may be the palette-driven "grogu"
                            // (not a predefined source to extract from) — fall back
                            // to tokyo-night for the structure then.
                            None => read_teleia_theme()?
                                .filter(|s| find_predefined(s).is_some())
                                .unwrap_or_else(|| "tokyo-night".to_string()),
                        };
                        let t = find_predefined(&slug).ok_or_else(|| {
                            anyhow!(
                                "unknown theme '{slug}' — known: {}",
                                predefined_themes()
                                    .iter()
                                    .map(|t| t.slug.clone())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        })?;
                        (t, None)
                    }
                }
            };
            println!("theme: {}", theme.slug);
            if !no_noctalia {
                println!("  {}", apply_noctalia(&theme, !light, dry_run)?);
            }
            if !no_niri {
                println!("  {}", apply_niri(&theme, dry_run)?);
            }
            if !no_hypr {
                println!("  {}", apply_hypr(&theme, dry_run)?);
            }
            if !no_teleia {
                println!("  {}", apply_teleia(&theme, dry_run)?);
            }
            if !no_vim {
                for line in apply_vim(&theme, dry_run)? {
                    println!("  {line}");
                }
            }
            if !no_kitty {
                println!("  {}", apply_kitty(&theme, dry_run)?);
            }
            if !no_ghostty {
                println!("  {}", apply_ghostty(&theme, dry_run)?);
            }
            if !no_tmux {
                println!("  {}", apply_tmux(&theme, dry_run)?);
            }
            if !no_zsh {
                println!("  {}", apply_zsh(&theme, dry_run)?);
            }
            if !no_sddm {
                for line in apply_sddm_greeter(&theme, wallpaper.as_deref(), dry_run)? {
                    println!("  {line}");
                }
            }
            if !no_kbd {
                println!("  {}", apply_kbd(&theme, dry_run)?);
            }
            if !no_starship {
                println!("  {}", apply_starship(&theme, dry_run)?);
            }
            if !no_fuzzel {
                println!("  {}", apply_fuzzel(&theme, dry_run)?);
            }
            if !no_lazygit {
                println!("  {}", apply_lazygit(&theme, dry_run)?);
            }
            if !no_bat {
                println!("  {}", apply_bat(&theme, dry_run)?);
            }
            if !no_fastfetch {
                println!("  {}", apply_fastfetch(&theme, dry_run)?);
            }
            if !no_btop {
                println!("  {}", apply_btop(&theme, dry_run)?);
            }
            if reload && !dry_run {
                for line in reload_live_apps() {
                    println!("  {line}");
                }
            } else if reload && dry_run {
                println!("  reload: skipped (dry-run)");
            }
            if dry_run {
                println!("(dry-run — no files written)");
            }
        }
    }
    Ok(())
}

// -------- path helpers --------

/// Atomic file write: stage to a sibling tempfile, fsync, then rename
/// over the target. `rename` on the same filesystem is atomic on POSIX,
/// so readers either see the old file or the new file — never a
/// truncated one. Used for files containing user data we must preserve.
fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("path has no parent: {}", path.display()))?;
    let fname = path
        .file_name()
        .ok_or_else(|| anyhow!("path has no filename: {}", path.display()))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(fname);
    tmp_name.push(".grogu.tmp");
    let tmp = parent.join(tmp_name);
    {
        use std::io::Write;
        let mut f =
            fs::File::create(&tmp).with_context(|| format!("create tempfile {}", tmp.display()))?;
        f.write_all(bytes)
            .with_context(|| format!("write tempfile {}", tmp.display()))?;
        f.sync_all()
            .with_context(|| format!("fsync tempfile {}", tmp.display()))?;
    }
    fs::rename(&tmp, path)
        .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;
    Ok(())
}

fn xdg_config() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(p));
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".config"))
        .ok_or_else(|| anyhow!("neither XDG_CONFIG_HOME nor HOME is set"))
}

fn xdg_data() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(p));
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".local/share"))
        .ok_or_else(|| anyhow!("neither XDG_DATA_HOME nor HOME is set"))
}

fn teleia_db_path() -> Result<PathBuf> {
    Ok(xdg_data()?.join("teleia/teleia.sqlite"))
}

fn noctalia_config_dir() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("NOCTALIA_CONFIG_DIR") {
        return Ok(PathBuf::from(p));
    }
    Ok(xdg_config()?.join("noctalia"))
}

fn niri_snippet_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("niri/grogu.kdl"))
}

fn hypr_snippet_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("hypr/grogu.lua"))
}

fn kitty_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("kitty/grogu.conf"))
}

fn ghostty_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("ghostty/themes/grogu"))
}

fn tmux_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("tmux/grogu.conf"))
}

fn zsh_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("zsh/grogu.zsh"))
}

fn sddm_greeter_bg_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GROGU_SDDM_GREETER_BG") {
        return PathBuf::from(p);
    }
    PathBuf::from("/usr/share/sddm/themes/noctalia/Assets/background.png")
}

fn sddm_greeter_conf_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GROGU_SDDM_GREETER_CONF") {
        return PathBuf::from(p);
    }
    PathBuf::from("/usr/share/sddm/themes/noctalia/theme.conf")
}

/// Both classic vim and neovim colorscheme dirs. We write to whichever
/// already exists; if neither exists, we create the neovim one (most
/// common today) and skip vim.
fn vim_colorscheme_paths() -> Result<Vec<PathBuf>> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("HOME is not set"))?;
    Ok(vec![
        home.join(".vim/colors/grogu.vim"),
        xdg_config()?.join("nvim/colors/grogu.vim"),
    ])
}

// -------- teleia: read + write the theme pref --------

fn read_teleia_theme() -> Result<Option<String>> {
    let path = teleia_db_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let conn = Connection::open(&path).with_context(|| format!("open {}", path.display()))?;
    // Same live DB as apply_teleia — wait out a brief lock instead of erroring.
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .with_context(|| format!("set busy_timeout on {}", path.display()))?;
    let mut stmt = conn.prepare("SELECT value FROM prefs WHERE key = 'theme'")?;
    let mut rows = stmt.query([])?;
    if let Some(row) = rows.next()? {
        Ok(Some(row.get::<_, String>(0)?))
    } else {
        Ok(None)
    }
}

fn apply_teleia(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = teleia_db_path()?;
    if !path.exists() {
        return Ok(format!(
            "teleia: skipped (no sqlite at {} — teleia hasn't run here)",
            path.display()
        ));
    }
    // For an extracted (wallpaper) palette we write the precise hex palette to
    // `prefs.grogu_palette` AND point teleia at its palette-driven "grogu" theme
    // (teleia 0.2.1+), so the whole UI follows the wallpaper rather than just the
    // nearest bundled theme. Predefined-mode runs keep the named slug and clear
    // the palette (empty string) so teleia reverts to that bundled theme on the
    // next signal.
    let teleia_slug = if theme.extracted {
        "grogu".to_string()
    } else {
        theme.slug.clone()
    };
    let palette_json = if theme.extracted {
        teleia_palette_json(theme)
    } else {
        String::new()
    };
    if dry_run {
        let mut msg = format!(
            "teleia: would set prefs.theme = '{teleia_slug}' in {}",
            path.display()
        );
        if theme.extracted {
            msg.push_str(&format!(
                "\n  teleia: would set prefs.grogu_palette = ({} bytes JSON)",
                palette_json.len()
            ));
        } else {
            msg.push_str("\n  teleia: would clear prefs.grogu_palette (predefined mode)");
        }
        return Ok(msg);
    }
    let conn = Connection::open(&path).with_context(|| format!("open {}", path.display()))?;
    // teleia's sqlite is live: teleia writes to it every turn, and grogu runs as
    // a wallpaper hook while teleia is up. Wait out a brief write lock rather than
    // failing with SQLITE_BUSY, which would abort the whole repaint here — teleia
    // is only the 3rd of grogu's targets, so the terminals/kbd/sddm after it
    // would be left unpainted.
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .with_context(|| format!("set busy_timeout on {}", path.display()))?;
    conn.execute(
        "INSERT OR REPLACE INTO prefs (key, value) VALUES ('theme', ?1)",
        params![teleia_slug],
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO prefs (key, value) VALUES ('grogu_palette', ?1)",
        params![palette_json],
    )?;
    let mut msg = format!(
        "teleia: set prefs.theme = '{teleia_slug}' in {}",
        path.display()
    );
    if theme.extracted {
        msg.push_str(&format!(
            "\n  teleia: set prefs.grogu_palette = ({} bytes JSON)",
            palette_json.len()
        ));
    } else {
        msg.push_str("\n  teleia: cleared prefs.grogu_palette (predefined mode)");
    }
    Ok(msg)
}

/// Serialize the palette as a flat JSON object of lowercase hex strings
/// (`{"bg":"#1a1b26",...}`). teleia's `set_custom_palette_from_json` requires
/// the ten core keys and reads the ten extended ones (orange, magenta,
/// light_fg, black, and the six brights) when present, falling back to a core
/// colour for any it's missing — so grogu ships all twenty.
fn teleia_palette_json(t: &Theme) -> String {
    serde_json::json!({
        "bg":            t.bg,
        "bg_hl":         t.bg_hl,
        "fg":            t.fg,
        "dim":           t.dim,
        "red":           t.red,
        "green":         t.green,
        "yellow":        t.yellow,
        "blue":          t.blue,
        "purple":        t.purple,
        "cyan":          t.cyan,
        "orange":        t.orange,
        "magenta":       t.magenta,
        "light_fg":      t.light_fg,
        "black":         t.black,
        "bright_red":    t.bright_red,
        "bright_green":  t.bright_green,
        "bright_yellow": t.bright_yellow,
        "bright_blue":   t.bright_blue,
        "bright_purple": t.bright_purple,
        "bright_cyan":   t.bright_cyan,
    })
    .to_string()
}

// -------- noctalia v5: the Grogu palette --------

/// Where Noctalia v5 reads the palette its config selects: `[theme] source =
/// "custom"` with `custom_palette = "Grogu"` loads `<config>/palettes/Grogu.json`.
fn noctalia_palette_path() -> Result<PathBuf> {
    Ok(noctalia_config_dir()?.join("palettes/Grogu.json"))
}

/// Every theme, extracted or predefined, reaches Noctalia as that one custom
/// palette, so the shell wears the colours grogu gives the terminals and
/// editors. Selecting a v5 built-in palette instead would take a GUI-state
/// override, which would then outrank the user's own config.
fn apply_noctalia(theme: &Theme, dark: bool, dry_run: bool) -> Result<String> {
    let path = noctalia_palette_path()?;
    let mode = if dark { "dark" } else { "light" };
    if dry_run {
        return Ok(format!(
            "noctalia: would write the Grogu palette to {} (mode {mode})",
            path.display()
        ));
    }
    write_noctalia_palette(&path, theme)?;
    Ok(format!(
        "noctalia: wrote the Grogu palette to {}{}",
        path.display(),
        nudge_noctalia(mode)
    ))
}

fn write_noctalia_palette(path: &Path, theme: &Theme) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    let pretty = serde_json::to_string_pretty(&noctalia_palette(theme))? + "\n";
    // The running shell may be reading it this instant: never a half file.
    atomic_write(path, pretty.as_bytes()).with_context(|| format!("write {}", path.display()))
}

/// The palette file: one variant per mode. grogu has one set of colours, so
/// both modes get it.
fn noctalia_palette(t: &Theme) -> Value {
    serde_json::json!({ "dark": noctalia_scheme_variant(t), "light": noctalia_scheme_variant(t) })
}

// Flat m-colour map: each palette mode's colours, and the keys the SDDM
// greeter's theme.conf takes.
fn noctalia_m_colors(t: &Theme) -> Value {
    serde_json::json!({
        "mPrimary": t.accent,
        "mOnPrimary": t.bg,
        "mSecondary": t.purple,
        "mOnSecondary": t.bg,
        "mTertiary": t.green,
        "mOnTertiary": t.bg,
        "mError": t.red,
        "mOnError": t.bg,
        "mSurface": t.bg,
        "mOnSurface": t.fg,
        "mSurfaceVariant": t.bg_hl,
        "mOnSurfaceVariant": t.fg,
        "mOutline": t.dim,
        "mShadow": t.black,
        "mHover": t.green,
        "mOnHover": t.bg,
    })
}

// One palette mode (m-colours + terminal sub-object), in the shape of
// Noctalia's own palette JSON.
fn noctalia_scheme_variant(t: &Theme) -> Value {
    let mut v = noctalia_m_colors(t);
    v.as_object_mut().unwrap().insert(
        "terminal".into(),
        serde_json::json!({
            "normal": {
                "black": t.black,
                "red": t.red,
                "green": t.green,
                "yellow": t.yellow,
                "blue": t.blue,
                "magenta": t.purple,
                "cyan": t.cyan,
                "white": t.fg,
            },
            "bright": {
                "black": t.dim,
                "red": t.bright_red,
                "green": t.bright_green,
                "yellow": t.bright_yellow,
                "blue": t.bright_blue,
                "magenta": t.bright_purple,
                "cyan": t.bright_cyan,
                "white": t.light_fg,
            },
            "foreground": t.fg,
            "background": t.bg,
            "selectionFg": t.fg,
            "selectionBg": t.bg_hl,
            "cursorText": t.bg,
            "cursor": t.fg,
        }),
    );
    v
}

/// Have a running Noctalia take the palette: `config-reload` re-resolves the
/// theme from disk. The mode is set only when it differs, because
/// `theme-mode-set` persists into Noctalia's GUI state. No running shell is
/// not an error: it reads the palette when it starts.
fn nudge_noctalia(mode: &str) -> String {
    let current = match Command::new("noctalia")
        .args(["msg", "theme-mode-get"])
        .stderr(Stdio::null())
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => return " (Noctalia is not running; it loads the palette when it starts)".into(),
    };
    let mode_ok = current == mode || noctalia_msg(&["theme-mode-set", mode]);
    let reload_ok = noctalia_msg(&["config-reload"]);
    match (mode_ok, reload_ok) {
        (true, true) => " (Noctalia reloaded)".into(),
        (false, true) => format!(" (Noctalia reloaded, but kept mode {current} over {mode})"),
        (_, false) => " (Noctalia did not reload; it loads the palette at its next start)".into(),
    }
}

fn noctalia_msg(args: &[&str]) -> bool {
    Command::new("noctalia")
        .arg("msg")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// -------- Hyprland: a Lua snippet with the active border colour --------

/// The snippet's one statement, also sent to a running Hyprland as it stands.
fn hypr_border_lua(theme: &Theme) -> String {
    format!(
        r#"hl.config({{ general = {{ col = {{ active_border = "rgba({}ff)" }} }} }})"#,
        theme.accent.trim_start_matches('#')
    )
}

/// Hyprland's Lua config (0.57 on): the active border takes the UI accent, as
/// niri's focus ring does. Only the active colour is set, so the inactive one
/// stays whatever the user's config chose. A machine without ~/.config/hypr is
/// skipped. Hyprland does not watch a file its config loads, so when one is
/// running the same statement goes to it through `hyprctl eval`, best-effort.
fn apply_hypr(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = hypr_snippet_path()?;
    let Some(dir) = path.parent().filter(|d| d.is_dir()) else {
        return Ok("hypr: skipped (no ~/.config/hypr — Hyprland isn't set up here)".to_string());
    };
    let statement = hypr_border_lua(theme);
    let body = format!(
        r#"-- Auto-generated by `grogu apply` — DO NOT EDIT.
-- Source: grogu theme `{slug}`.
--
-- Load it once from ~/.config/hypr/hyprland.lua, after your own hl.config:
--     pcall(require, "grogu")
-- Re-run `grogu apply` to repaint; a running Hyprland is updated at once.

{statement}
"#,
        slug = theme.slug,
    );
    if dry_run {
        return Ok(format!(
            "hypr: would write {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    fs::write(dir.join("grogu.lua"), &body).with_context(|| format!("write {}", path.display()))?;
    let live = if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        match Command::new("hyprctl").args(["eval", &statement]).output() {
            Ok(out) if out.status.success() => " (running Hyprland updated)",
            _ => " (running Hyprland not updated: hyprctl eval failed)",
        }
    } else {
        ""
    };
    Ok(format!(
        "hypr: wrote {} bytes to {}{live}",
        body.len(),
        path.display()
    ))
}

// -------- niri: include-able KDL snippet --------

fn apply_niri(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = niri_snippet_path()?;
    let body = format!(
        r#"// Auto-generated by `grogu apply` — DO NOT EDIT.
// Source: grogu theme `{slug}`.
//
// Add this once to your ~/.config/niri/config.kdl (anywhere at top level):
//     include "grogu.kdl"
// niri live-reloads on save; re-run `grogu apply` to repaint.

layout {{
    focus-ring {{
        width 2
        active-color  "{accent}"
        inactive-color "{dim}"
    }}
}}

// Floating teleia panel keyed by app-id; pairs with the dotfiles'
// `kitty --class telia-float -e teleia` launcher (Mod+T).
window-rule {{
    match app-id="telia-float"
    focus-ring {{
        active-color  "{purple}"
        inactive-color "{dim}"
        width 2
    }}
    border {{ off; }}
    geometry-corner-radius 12 12 12 12
}}
"#,
        slug = theme.slug,
        // The UI accent, so the ring matches the Noctalia bar and the keyboard.
        accent = theme.accent,
        dim = theme.dim,
        purple = theme.purple,
    );
    if dry_run {
        return Ok(format!(
            "niri: would write {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    fs::write(&path, &body).with_context(|| format!("write {}", path.display()))?;
    Ok(format!(
        "niri: wrote {} bytes to {}",
        body.len(),
        path.display()
    ))
}

// -------- vim: emit a colorscheme file --------

fn apply_vim(theme: &Theme, dry_run: bool) -> Result<Vec<String>> {
    let body = vim_colorscheme(theme);
    let mut reports = Vec::new();
    let targets = vim_colorscheme_paths()?;
    let mut wrote_any = false;
    for path in &targets {
        let parent_exists = path.parent().map(|p| p.parent()).is_some()
            && path
                .parent()
                .and_then(|p| p.parent())
                .map(|gp| gp.exists())
                .unwrap_or(false);
        // Only write if the editor is plausibly installed — i.e. the
        // grandparent dir (~/.vim or ~/.config/nvim) exists. This avoids
        // creating ~/.vim/colors/ on machines without vim.
        if !parent_exists {
            continue;
        }
        wrote_any = true;
        if dry_run {
            reports.push(format!(
                "vim: would write {} bytes to {}",
                body.len(),
                path.display()
            ));
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
        }
        fs::write(path, &body).with_context(|| format!("write {}", path.display()))?;
        reports.push(format!(
            "vim: wrote {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    if !wrote_any {
        // Default install spot: neovim. Create its colors/ dir and
        // write there. Users running classic vim can symlink or re-run
        // grogu after `mkdir -p ~/.vim/colors`.
        let nvim = targets
            .iter()
            .find(|p| p.to_string_lossy().contains("nvim"))
            .ok_or_else(|| anyhow!("vim colorscheme path enumeration is empty"))?;
        if dry_run {
            reports.push(format!(
                "vim: would write {} bytes to {} (neither vim nor nvim dir exists; defaulting to nvim)",
                body.len(),
                nvim.display()
            ));
        } else {
            if let Some(parent) = nvim.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("mkdir {}", parent.display()))?;
            }
            fs::write(nvim, &body).with_context(|| format!("write {}", nvim.display()))?;
            reports.push(format!(
                "vim: wrote {} bytes to {} (created nvim colors dir)",
                body.len(),
                nvim.display()
            ));
        }
    }
    Ok(reports)
}

fn vim_colorscheme(theme: &Theme) -> String {
    // A full colorscheme: the classic syntax groups plus Treesitter
    // captures, LSP semantic tokens, diagnostics and the common plugins, so
    // modern neovim renders entirely in the palette. Classic vim ignores the
    // nvim-only (@-prefixed, Diagnostic*, plugin) groups and falls back to the
    // classic ones above.
    format!(
        r#"" grogu — generated by `grogu apply --theme {slug}`.
" Re-run grogu to refresh. To activate, add to your .vimrc / init.vim:
"     colorscheme grogu

hi clear
if exists("syntax_on") | syntax reset | endif
let g:colors_name = "grogu"
set background=dark

" --- editor chrome ---
hi Normal       guifg={fg}    guibg={bg}
hi NormalFloat  guifg={fg}    guibg={bg_hl}
hi LineNr       guifg={dim}   guibg=NONE
hi CursorLineNr guifg={yellow} guibg=NONE gui=bold
hi CursorLine                  guibg={bg_hl} cterm=NONE
hi CursorColumn                guibg={bg_hl}
hi Visual                      guibg={bg_hl}
hi VertSplit    guifg={dim}   guibg=NONE
hi StatusLine   guifg={fg}    guibg={bg_hl} gui=bold
hi StatusLineNC guifg={dim}   guibg={bg_hl}
hi Pmenu        guifg={fg}    guibg={bg_hl}
hi PmenuSel     guifg={bg}    guibg={purple} gui=bold
hi PmenuSbar                   guibg={bg_hl}
hi PmenuThumb                  guibg={purple}
hi MatchParen   guifg={cyan}  guibg=NONE gui=bold,underline
hi Search       guifg={bg}    guibg={yellow}
hi IncSearch    guifg={bg}    guibg={red}
hi Folded       guifg={dim}   guibg={bg_hl}
hi ColorColumn                 guibg={bg_hl}
hi SignColumn   guifg={dim}   guibg=NONE
hi NonText      guifg={dim}
hi SpecialKey   guifg={dim}
hi Directory    guifg={blue}
hi Title        guifg={purple} gui=bold

" --- syntax ---
hi Comment      guifg={dim}   gui=italic
hi Constant     guifg={orange}
hi String       guifg={green}
hi Number       guifg={orange}
hi Boolean      guifg={orange}
hi Float        guifg={orange}
hi Identifier   guifg={fg}
hi Function     guifg={blue}  gui=bold
hi Statement    guifg={purple}
hi Conditional  guifg={purple}
hi Repeat       guifg={purple}
hi Label        guifg={purple}
hi Operator     guifg={cyan}
hi Keyword      guifg={purple}
hi Exception    guifg={red}
hi PreProc      guifg={cyan}
hi Include      guifg={cyan}
hi Define       guifg={cyan}
hi Macro        guifg={cyan}
hi PreCondit    guifg={cyan}
hi Type         guifg={cyan}
hi StorageClass guifg={purple}
hi Structure    guifg={cyan}
hi Typedef      guifg={cyan}
hi Special      guifg={magenta}
hi SpecialChar  guifg={magenta}
hi Tag          guifg={magenta}
hi Delimiter    guifg={fg}
hi SpecialComment guifg={dim} gui=italic
hi Debug        guifg={magenta}
hi Underlined   guifg={blue}  gui=underline
hi Error        guifg={red}   guibg=NONE
hi Todo         guifg={yellow} guibg={bg_hl} gui=bold
hi DiffAdd      guifg={green} guibg={bg_hl}
hi DiffChange   guifg={yellow} guibg={bg_hl}
hi DiffDelete   guifg={red}   guibg={bg_hl}
hi DiffText     guifg={blue}  guibg={bg_hl} gui=bold

" --- diagnostics (nvim) ---
hi DiagnosticError guifg={red}
hi DiagnosticWarn  guifg={yellow}
hi DiagnosticInfo  guifg={blue}
hi DiagnosticHint  guifg={cyan}
hi DiagnosticOk    guifg={green}
hi DiagnosticUnnecessary guifg={dim} gui=undercurl
hi DiagnosticDeprecated  guifg={dim} gui=strikethrough
hi DiagnosticUnderlineError guisp={red}    gui=undercurl
hi DiagnosticUnderlineWarn  guisp={yellow} gui=undercurl
hi DiagnosticUnderlineInfo  guisp={blue}   gui=undercurl
hi DiagnosticUnderlineHint  guisp={cyan}   gui=undercurl
hi link DiagnosticVirtualTextError DiagnosticError
hi link DiagnosticVirtualTextWarn  DiagnosticWarn
hi link DiagnosticVirtualTextInfo  DiagnosticInfo
hi link DiagnosticVirtualTextHint  DiagnosticHint
hi link DiagnosticSignError DiagnosticError
hi link DiagnosticSignWarn  DiagnosticWarn
hi link DiagnosticSignInfo  DiagnosticInfo
hi link DiagnosticSignHint  DiagnosticHint

" --- extra editor chrome ---
hi WinSeparator guifg={dim}    guibg=NONE
hi FloatBorder  guifg={dim}    guibg={bg_hl}
hi FloatTitle   guifg={purple} guibg={bg_hl} gui=bold
hi EndOfBuffer  guifg={bg}
hi Conceal      guifg={dim}
hi Whitespace   guifg={bg_hl}
hi QuickFixLine                guibg={bg_hl} gui=bold
hi WildMenu     guifg={bg}     guibg={purple}
hi WinBar       guifg={fg}     guibg=NONE gui=bold
hi WinBarNC     guifg={dim}    guibg=NONE
hi ModeMsg      guifg={fg}     gui=bold
hi MoreMsg      guifg={green}
hi Question     guifg={green}
hi WarningMsg   guifg={yellow}
hi ErrorMsg     guifg={red}
hi SpellBad     guisp={red}    gui=undercurl
hi SpellCap     guisp={yellow} gui=undercurl
hi SpellRare    guisp={purple} gui=undercurl
hi SpellLocal   guisp={cyan}   gui=undercurl
hi TabLine      guifg={dim}    guibg={bg_hl}
hi TabLineSel   guifg={fg}     guibg={bg} gui=bold
hi TabLineFill                 guibg={bg_hl}
hi Cursor       guifg={bg}     guibg={fg}
hi TermCursor   guifg={bg}     guibg={fg}

" --- treesitter (nvim) ---
hi @variable             guifg={fg}
hi @variable.builtin     guifg={red}
hi @variable.parameter   guifg={orange}
hi @variable.member      guifg={cyan}
hi @constant             guifg={orange}
hi @constant.builtin     guifg={orange} gui=bold
hi @constant.macro       guifg={cyan}
hi @module               guifg={cyan}
hi @label                guifg={purple}
hi @string               guifg={green}
hi @string.escape        guifg={magenta}
hi @string.special       guifg={magenta}
hi @string.regexp        guifg={magenta}
hi @character            guifg={green}
hi @character.special    guifg={magenta}
hi @boolean              guifg={orange}
hi @number               guifg={orange}
hi @number.float         guifg={orange}
hi @type                 guifg={cyan}
hi @type.builtin         guifg={cyan}   gui=italic
hi @type.definition      guifg={cyan}
hi @attribute            guifg={cyan}
hi @property             guifg={cyan}
hi @function             guifg={blue}   gui=bold
hi @function.builtin     guifg={bright_blue}
hi @function.call        guifg={blue}
hi @function.macro       guifg={cyan}
hi @function.method      guifg={blue}   gui=bold
hi @function.method.call guifg={blue}
hi @constructor          guifg={cyan}
hi @operator             guifg={cyan}
hi @keyword              guifg={purple}
hi @keyword.function     guifg={purple}
hi @keyword.operator     guifg={cyan}
hi @keyword.return       guifg={purple} gui=italic
hi @keyword.conditional  guifg={purple}
hi @keyword.repeat       guifg={purple}
hi @keyword.exception    guifg={red}
hi @keyword.import       guifg={cyan}
hi @keyword.directive    guifg={cyan}
hi @punctuation.delimiter guifg={dim}
hi @punctuation.bracket  guifg={fg}
hi @punctuation.special  guifg={magenta}
hi @comment              guifg={dim}    gui=italic
hi @comment.documentation guifg={dim}
hi @comment.error        guifg={bg}     guibg={red}
hi @comment.warning      guifg={bg}     guibg={yellow}
hi @comment.todo         guifg={bg}     guibg={purple}
hi @comment.note         guifg={bg}     guibg={cyan}
hi @tag                  guifg={magenta}
hi @tag.attribute        guifg={orange}
hi @tag.delimiter        guifg={fg}
hi @markup.heading       guifg={purple} gui=bold
hi @markup.strong        gui=bold
hi @markup.italic        gui=italic
hi @markup.strikethrough gui=strikethrough
hi @markup.link          guifg={blue}   gui=underline
hi @markup.link.url      guifg={cyan}   gui=underline
hi @markup.raw           guifg={green}
hi @markup.list          guifg={cyan}
hi @markup.quote         guifg={dim}    gui=italic
hi @diff.plus            guifg={green}
hi @diff.minus           guifg={red}
hi @diff.delta           guifg={yellow}

" --- lsp semantic tokens (nvim) ---
hi link @lsp.type.variable   @variable
hi link @lsp.type.parameter  @variable.parameter
hi link @lsp.type.property   @variable.member
hi link @lsp.type.function   @function
hi link @lsp.type.method     @function.method
hi link @lsp.type.class      @type
hi link @lsp.type.struct     @type
hi link @lsp.type.enum       @type
hi link @lsp.type.interface  @type
hi link @lsp.type.enumMember @constant
hi link @lsp.type.namespace  @module
hi link @lsp.type.keyword    @keyword
hi link @lsp.type.comment    @comment
hi link @lsp.type.string     @string
hi link @lsp.type.number     @number
hi link @lsp.type.macro      @constant.macro
hi link @lsp.type.decorator  @attribute

" --- plugins ---
" gitsigns
hi GitSignsAdd    guifg={green}
hi GitSignsChange guifg={yellow}
hi GitSignsDelete guifg={red}
hi link GitSignsAddNr    GitSignsAdd
hi link GitSignsChangeNr GitSignsChange
hi link GitSignsDeleteNr GitSignsDelete
" nvim-cmp / blink.cmp
hi CmpItemAbbr           guifg={fg}
hi CmpItemAbbrMatch      guifg={blue} gui=bold
hi CmpItemAbbrMatchFuzzy guifg={blue}
hi CmpItemAbbrDeprecated guifg={dim}  gui=strikethrough
hi CmpItemKind           guifg={cyan}
hi CmpItemMenu           guifg={dim}
hi link BlinkCmpLabel      CmpItemAbbr
hi link BlinkCmpLabelMatch CmpItemAbbrMatch
hi link BlinkCmpKind       CmpItemKind
" neo-tree + nvim-tree
hi link NeoTreeDirectoryName Directory
hi NeoTreeDirectoryIcon  guifg={blue}
hi NeoTreeRootName       guifg={purple} gui=bold
hi NeoTreeGitModified    guifg={yellow}
hi NeoTreeGitAdded       guifg={green}
hi NeoTreeGitDeleted     guifg={red}
hi NeoTreeGitUntracked   guifg={dim}
hi NeoTreeIndentMarker   guifg={bg_hl}
hi NvimTreeFolderName    guifg={blue}
hi NvimTreeFolderIcon    guifg={blue}
hi NvimTreeRootFolder    guifg={purple} gui=bold
hi NvimTreeGitDirty      guifg={yellow}
hi NvimTreeGitNew        guifg={green}
hi NvimTreeSpecialFile   guifg={magenta}
hi NvimTreeIndentMarker  guifg={bg_hl}
" indent-blankline (v3 ibl + v2)
hi IblIndent guifg={bg_hl}
hi IblScope  guifg={dim}
hi link IndentBlanklineChar        IblIndent
hi link IndentBlanklineContextChar IblScope
" flash
hi FlashBackdrop guifg={dim}
hi FlashLabel    guifg={bg} guibg={red}    gui=bold
hi FlashMatch    guifg={bg} guibg={yellow}
hi FlashCurrent  guifg={bg} guibg={green}
" bufferline
hi link BufferLineFill TabLineFill
hi BufferLineBufferSelected guifg={fg}  gui=bold
hi BufferLineBufferVisible  guifg={dim}
" telescope
hi TelescopeBorder         guifg={dim}
hi TelescopeTitle          guifg={purple} gui=bold
hi TelescopeSelection                     guibg={bg_hl}
hi TelescopeSelectionCaret guifg={red}
hi TelescopeMatching       guifg={yellow} gui=bold
hi TelescopePromptPrefix   guifg={purple}

" --- terminal colors (nvim) ---
let g:terminal_color_0  = "{bg}"
let g:terminal_color_1  = "{red}"
let g:terminal_color_2  = "{green}"
let g:terminal_color_3  = "{yellow}"
let g:terminal_color_4  = "{blue}"
let g:terminal_color_5  = "{purple}"
let g:terminal_color_6  = "{cyan}"
let g:terminal_color_7  = "{fg}"
let g:terminal_color_8  = "{dim}"
let g:terminal_color_9  = "{bright_red}"
let g:terminal_color_10 = "{bright_green}"
let g:terminal_color_11 = "{bright_yellow}"
let g:terminal_color_12 = "{bright_blue}"
let g:terminal_color_13 = "{bright_purple}"
let g:terminal_color_14 = "{bright_cyan}"
let g:terminal_color_15 = "{fg}"
"#,
        slug = theme.slug,
        bg = theme.bg,
        bg_hl = theme.bg_hl,
        fg = theme.fg,
        dim = theme.dim,
        orange = theme.orange,
        magenta = theme.magenta,
        red = theme.red,
        green = theme.green,
        yellow = theme.yellow,
        blue = theme.blue,
        purple = theme.purple,
        cyan = theme.cyan,
        bright_red = theme.bright_red,
        bright_green = theme.bright_green,
        bright_yellow = theme.bright_yellow,
        bright_blue = theme.bright_blue,
        bright_purple = theme.bright_purple,
        bright_cyan = theme.bright_cyan,
    )
}

// -------- kitty: theme.conf include --------

fn apply_kitty(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = kitty_path()?;
    let body = kitty_conf(theme);
    if dry_run {
        return Ok(format!(
            "kitty: would write {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    fs::write(&path, &body).with_context(|| format!("write {}", path.display()))?;
    Ok(format!(
        "kitty: wrote {} bytes to {}",
        body.len(),
        path.display()
    ))
}

fn kitty_conf(theme: &Theme) -> String {
    // kitty's theme directives: key whitespace #rrggbb. Activate by
    // adding `include grogu.conf` to ~/.config/kitty/kitty.conf, then
    // SIGUSR1 to reload, or Ctrl+Shift+F5 (kitty's default reload key).
    format!(
        "# grogu — generated by `grogu apply --theme {slug}`.
# Activate in ~/.config/kitty/kitty.conf:
#     include grogu.conf
# Reload with `kill -SIGUSR1 $(pgrep kitty)` or restart kitty.

background            {bg}
foreground            {fg}
selection_background  {bg_hl}
selection_foreground  {fg}
cursor                {fg}
cursor_text_color     {bg}
url_color             {blue}

# normal
color0  {black}
color1  {red}
color2  {green}
color3  {yellow}
color4  {blue}
color5  {purple}
color6  {cyan}
color7  {light_fg}

# bright
color8  {dim}
color9  {bright_red}
color10 {bright_green}
color11 {bright_yellow}
color12 {bright_blue}
color13 {bright_purple}
color14 {bright_cyan}
color15 {fg}
",
        slug = theme.slug,
        bg = theme.bg,
        bg_hl = theme.bg_hl,
        fg = theme.fg,
        dim = theme.dim,
        black = theme.black,
        light_fg = theme.light_fg,
        red = theme.red,
        green = theme.green,
        yellow = theme.yellow,
        blue = theme.blue,
        purple = theme.purple,
        cyan = theme.cyan,
        bright_red = theme.bright_red,
        bright_green = theme.bright_green,
        bright_yellow = theme.bright_yellow,
        bright_blue = theme.bright_blue,
        bright_purple = theme.bright_purple,
        bright_cyan = theme.bright_cyan,
    )
}

// -------- ghostty: themes/grogu --------

fn apply_ghostty(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = ghostty_path()?;
    let body = ghostty_conf(theme);
    if dry_run {
        return Ok(format!(
            "ghostty: would write {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    fs::write(&path, &body).with_context(|| format!("write {}", path.display()))?;
    Ok(format!(
        "ghostty: wrote {} bytes to {}",
        body.len(),
        path.display()
    ))
}

fn ghostty_conf(theme: &Theme) -> String {
    // ghostty's theme format: `key = value` per line, palette entries
    // use `palette = N=#rrggbb`. Activate by adding `theme = grogu` to
    // ~/.config/ghostty/config; ghostty live-reloads on save.
    format!(
        "# grogu — generated by `grogu apply --theme {slug}`.
# Activate in ~/.config/ghostty/config:
#     theme = grogu
# ghostty live-reloads on save.

background = {bg}
foreground = {fg}
selection-background = {bg_hl}
selection-foreground = {fg}
cursor-color = {fg}
cursor-text = {bg}

palette = 0={black}
palette = 1={red}
palette = 2={green}
palette = 3={yellow}
palette = 4={blue}
palette = 5={purple}
palette = 6={cyan}
palette = 7={light_fg}
palette = 8={dim}
palette = 9={bright_red}
palette = 10={bright_green}
palette = 11={bright_yellow}
palette = 12={bright_blue}
palette = 13={bright_purple}
palette = 14={bright_cyan}
palette = 15={fg}
",
        slug = theme.slug,
        bg = theme.bg,
        bg_hl = theme.bg_hl,
        fg = theme.fg,
        dim = theme.dim,
        black = theme.black,
        light_fg = theme.light_fg,
        red = theme.red,
        green = theme.green,
        yellow = theme.yellow,
        blue = theme.blue,
        purple = theme.purple,
        cyan = theme.cyan,
        bright_red = theme.bright_red,
        bright_green = theme.bright_green,
        bright_yellow = theme.bright_yellow,
        bright_blue = theme.bright_blue,
        bright_purple = theme.bright_purple,
        bright_cyan = theme.bright_cyan,
    )
}

// -------- tmux: include-able set-option fragment --------

fn apply_tmux(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = tmux_path()?;
    let body = tmux_conf(theme);
    if dry_run {
        return Ok(format!(
            "tmux: would write {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    fs::write(&path, &body).with_context(|| format!("write {}", path.display()))?;
    Ok(format!(
        "tmux: wrote {} bytes to {}",
        body.len(),
        path.display()
    ))
}

fn tmux_conf(theme: &Theme) -> String {
    format!(
        "# grogu — generated by `grogu apply --theme {slug}`.
# Activate in ~/.config/tmux/tmux.conf (last line, so it wins):
#     source-file ~/.config/tmux/grogu.conf
# Live-reload: `tmux source-file ~/.config/tmux/grogu.conf`

# Core panes / messages / mode
set -g pane-border-style          \"fg={dim}\"
set -g pane-active-border-style   \"fg={orange}\"
set -g message-style              \"bg={bg_hl},fg={orange},bold\"
set -g message-command-style      \"bg={bg_hl},fg={orange}\"
setw -g mode-style                \"bg={bg_hl},fg={fg},bold\"
set -g popup-border-style         \"fg={dim}\"

# Status bar base
set -g status-style \"bg=default,fg={fg}\"

# Status-left: session badge (red when prefix is held) + whoami
set -g status-left \"\\
#[bg=#{{?client_prefix,{red},{orange}}},fg={bg},bold]  #S \\
#[bg={bg_hl},fg=#{{?client_prefix,{red},{orange}}}]\\
#[bg={bg_hl},fg={light_fg}] #(whoami) \\
#[bg=default,fg={bg_hl}] \"

# Status-right: git · ram · loadavg · clock · date
set -g status-right \"\\
#[fg={bg_hl},bg=default]\\
#[bg={bg_hl},fg={green}]  #(cd #{{pane_current_path}}; git branch --show-current 2>/dev/null || echo '-') \\
#[bg={black},fg={bg_hl}]\\
#[bg={black},fg={purple}]  #(~/.config/tmux/scripts/mem.sh) \\
#[bg={bg_hl},fg={black}]\\
#[bg={bg_hl},fg={cyan}]  #(cat /proc/loadavg | cut -d' ' -f1) \\
#[bg={orange},fg={bg_hl}]\\
#[bg={orange},fg={bg},bold]  %H:%M \\
#[bg={purple},fg={orange}]\\
#[bg={purple},fg={bg},bold] %d-%b \"

# Window tabs
setw -g window-status-format \"\\
#[fg=default,bg={black}]\\
#[fg={dim},bg={black}] #I  #W \\
#[fg={black},bg=default]\"

setw -g window-status-current-format \"\\
#[fg=default,bg={bg_hl}]\\
#[fg={orange},bg={bg_hl},bold] #I  #W#{{?window_zoomed_flag, ,}} \\
#[fg={bg_hl},bg=default]\"
",
        slug = theme.slug,
        bg = theme.bg,
        bg_hl = theme.bg_hl,
        fg = theme.fg,
        dim = theme.dim,
        black = theme.black,
        light_fg = theme.light_fg,
        red = theme.red,
        green = theme.green,
        orange = theme.orange,
        purple = theme.purple,
        cyan = theme.cyan,
    )
}

// -------- zsh: source-able fzf colour export --------

fn apply_zsh(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = zsh_path()?;
    let body = zsh_conf(theme);
    if dry_run {
        return Ok(format!(
            "zsh: would write {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    atomic_write(&path, body.as_bytes())?;
    Ok(format!(
        "zsh: wrote {} bytes to {}",
        body.len(),
        path.display()
    ))
}

/// fzf reads FZF_DEFAULT_OPTS; later `--color` flags win per key, so we append
/// the palette after ~/.zshrc's own opts rather than owning the whole var.
fn zsh_conf(theme: &Theme) -> String {
    format!(
        "# grogu — generated. Source LAST from ~/.zshrc so it wins:
#     [[ -f ~/.config/zsh/grogu.zsh ]] && source ~/.config/zsh/grogu.zsh
export FZF_DEFAULT_OPTS=\"${{FZF_DEFAULT_OPTS}} \\
  --color=bg+:{bg_hl},bg:{bg},fg:{fg},fg+:{fg} \\
  --color=hl:{orange},hl+:{cyan},info:{green},marker:{red} \\
  --color=prompt:{orange},spinner:{purple},pointer:{purple},header:{orange} \\
  --color=border:{dim},label:{fg},query:{fg}\"
",
        bg = theme.bg,
        bg_hl = theme.bg_hl,
        fg = theme.fg,
        orange = theme.orange,
        cyan = theme.cyan,
        green = theme.green,
        red = theme.red,
        purple = theme.purple,
        dim = theme.dim,
    )
}

// -------- "native redirect" targets: apps with no include of their own --------
// grogu renders these to ~/.cache/grogu/ and the shell / launcher points each
// app at the rendered file (STARSHIP_CONFIG, `fuzzel --config`, LG_CONFIG_FILE).
// The tracked configs stay valid and are the pre-grogu fallback.

fn grogu_cache_dir() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .ok_or_else(|| anyhow!("neither XDG_CACHE_HOME nor HOME is set"))?;
    Ok(base.join("grogu"))
}

/// Replace the twelve recognised palette hexes in `src` with the live theme's
/// values, leaving every other byte — layout, keys, and the neutral in-between
/// shades that have no palette slot — untouched. Two passes via NUL
/// placeholders so a live value that happens to equal another source hex can't
/// chain. The tracked configs carry the torch palette as their committed
/// fallback, so on the torch this is a no-op and on any other wallpaper it
/// repaints exactly the roles grogu owns. Matches lowercase `rrggbb` with or
/// without a leading `#` (fuzzel writes `rrggbbaa`), so the alpha suffix rides
/// along untouched.
fn recolor_from_palette(src: &str, theme: &Theme) -> String {
    let map: [(&str, &str); 12] = [
        ("151314", theme.bg.as_str()),
        ("322a2c", theme.bg_hl.as_str()),
        ("0e0a0b", theme.black.as_str()),
        ("434148", theme.dim.as_str()),
        ("d2d1d3", theme.fg.as_str()),
        ("f73743", theme.orange.as_str()),
        ("cf6262", theme.red.as_str()),
        ("918444", theme.green.as_str()),
        ("bb7238", theme.yellow.as_str()),
        ("5d8f67", theme.cyan.as_str()),
        ("7e85c0", theme.purple.as_str()),
        ("df9155", theme.bright_yellow.as_str()),
    ];
    let mut s = src.to_string();
    for (i, (from, _)) in map.iter().enumerate() {
        s = s.replace(from, &format!("\u{0}{i}\u{0}"));
    }
    for (i, (_, to)) in map.iter().enumerate() {
        s = s.replace(&format!("\u{0}{i}\u{0}"), to.trim_start_matches('#'));
    }
    s
}

fn render_recolor(
    label: &str,
    src: &Path,
    out: &Path,
    theme: &Theme,
    dry_run: bool,
) -> Result<String> {
    if !src.exists() {
        return Ok(format!(
            "{label}: skipped (no {} to recolour)",
            src.display()
        ));
    }
    let body = fs::read_to_string(src).with_context(|| format!("read {}", src.display()))?;
    let painted = recolor_from_palette(&body, theme);
    if dry_run {
        return Ok(format!(
            "{label}: would recolour {} -> {} ({} bytes)",
            src.display(),
            out.display(),
            painted.len()
        ));
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    atomic_write(out, painted.as_bytes())?;
    Ok(format!("{label}: recoloured -> {}", out.display()))
}

fn apply_starship(theme: &Theme, dry_run: bool) -> Result<String> {
    let src = xdg_config()?.join("starship.toml");
    let out = grogu_cache_dir()?.join("starship.toml");
    render_recolor("starship", &src, &out, theme, dry_run)
}

fn apply_fuzzel(theme: &Theme, dry_run: bool) -> Result<String> {
    let src = xdg_config()?.join("fuzzel/fuzzel.ini");
    let out = grogu_cache_dir()?.join("fuzzel.ini");
    render_recolor("fuzzel", &src, &out, theme, dry_run)
}

/// lazygit merges every file in `LG_CONFIG_FILE` left-to-right, so grogu writes
/// a theme-only overlay and ~/.zshrc appends it after the tracked config.yml.
fn apply_lazygit(theme: &Theme, dry_run: bool) -> Result<String> {
    let out = grogu_cache_dir()?.join("lazygit.yml");
    let body = format!(
        "# grogu — generated. lazygit merges this over config.yml via LG_CONFIG_FILE.
gui:
  theme:
    activeBorderColor: [\"{orange}\", bold]
    inactiveBorderColor: [\"{dim}\"]
    optionsTextColor: [\"{orange}\"]
    selectedLineBgColor: [\"{bg_hl}\"]
    cherryPickedCommitBgColor: [\"{bg_hl}\"]
    cherryPickedCommitFgColor: [\"{fg}\"]
    unstagedChangesColor: [\"{red}\"]
    defaultFgColor: [\"{fg}\"]
    searchingActiveBorderColor: [\"{yellow}\"]
",
        orange = theme.orange,
        dim = theme.dim,
        bg_hl = theme.bg_hl,
        fg = theme.fg,
        red = theme.red,
        yellow = theme.yellow,
    );
    if dry_run {
        return Ok(format!(
            "lazygit: would write {} bytes to {}",
            body.len(),
            out.display()
        ));
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    atomic_write(&out, body.as_bytes())?;
    Ok(format!(
        "lazygit: wrote {} bytes to {}",
        body.len(),
        out.display()
    ))
}

fn bat_theme_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("bat/themes/grogu.tmTheme"))
}

/// A base16-style TextMate theme painted from the palette — bat (the `cat`
/// alias) and delta read it once `.gitconfig` names `grogu`. Rebuilding bat's
/// cache is slow (~1s), so only do it when the generated theme actually
/// changed: on a torch re-apply the body is identical and the rebuild is
/// skipped.
fn btop_theme_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("btop/themes/grogu.theme"))
}

/// A btop++ theme from the palette. btop fills any unset key with its default,
/// so this sets the surfaces, boxes and the meter/graph gradients that carry
/// the palette's colours.
fn btop_theme(t: &Theme) -> String {
    let Theme {
        bg,
        bg_hl,
        fg,
        dim,
        accent,
        red,
        green,
        yellow,
        blue,
        purple,
        cyan,
        orange,
        magenta,
        ..
    } = t;
    format!(
        "# grogu-generated btop theme\n\
         theme[main_bg]=\"{bg}\"\n\
         theme[main_fg]=\"{fg}\"\n\
         theme[title]=\"{fg}\"\n\
         theme[hi_fg]=\"{accent}\"\n\
         theme[selected_bg]=\"{bg_hl}\"\n\
         theme[selected_fg]=\"{accent}\"\n\
         theme[inactive_fg]=\"{dim}\"\n\
         theme[graph_text]=\"{fg}\"\n\
         theme[meter_bg]=\"{bg_hl}\"\n\
         theme[proc_misc]=\"{green}\"\n\
         theme[cpu_box]=\"{dim}\"\n\
         theme[mem_box]=\"{dim}\"\n\
         theme[net_box]=\"{dim}\"\n\
         theme[proc_box]=\"{dim}\"\n\
         theme[div_line]=\"{dim}\"\n\
         theme[temp_start]=\"{green}\"\n\
         theme[temp_mid]=\"{yellow}\"\n\
         theme[temp_end]=\"{red}\"\n\
         theme[cpu_start]=\"{cyan}\"\n\
         theme[cpu_mid]=\"{blue}\"\n\
         theme[cpu_end]=\"{purple}\"\n\
         theme[free_start]=\"{green}\"\n\
         theme[free_mid]=\"{cyan}\"\n\
         theme[free_end]=\"{blue}\"\n\
         theme[cached_start]=\"{blue}\"\n\
         theme[cached_mid]=\"{purple}\"\n\
         theme[cached_end]=\"{magenta}\"\n\
         theme[available_start]=\"{yellow}\"\n\
         theme[available_mid]=\"{orange}\"\n\
         theme[available_end]=\"{red}\"\n\
         theme[used_start]=\"{green}\"\n\
         theme[used_mid]=\"{yellow}\"\n\
         theme[used_end]=\"{red}\"\n\
         theme[download_start]=\"{cyan}\"\n\
         theme[download_mid]=\"{blue}\"\n\
         theme[download_end]=\"{purple}\"\n\
         theme[upload_start]=\"{orange}\"\n\
         theme[upload_mid]=\"{red}\"\n\
         theme[upload_end]=\"{magenta}\"\n\
         theme[process_start]=\"{cyan}\"\n\
         theme[process_mid]=\"{blue}\"\n\
         theme[process_end]=\"{purple}\"\n"
    )
}

/// Point btop's config at the grogu theme, if btop has a config to point. btop
/// rewrites its own `btop.conf` on exit, so this edits in place when the file
/// exists and otherwise leaves a hint. Returns a suffix for the apply message.
fn set_btop_theme_pref() -> Result<String> {
    let conf = xdg_config()?.join("btop/btop.conf");
    let Ok(cur) = fs::read_to_string(&conf) else {
        return Ok(format!(
            "; set `color_theme = \"grogu\"` in {} to use it",
            conf.display()
        ));
    };
    if cur
        .lines()
        .any(|l| l.trim_start().starts_with("color_theme") && l.contains("\"grogu\""))
    {
        return Ok(String::new());
    }
    let mut set = false;
    let mut out: Vec<String> = cur
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("color_theme") {
                set = true;
                "color_theme = \"grogu\"".to_string()
            } else {
                l.to_string()
            }
        })
        .collect();
    if !set {
        out.push("color_theme = \"grogu\"".to_string());
    }
    let mut body = out.join("\n");
    if cur.ends_with('\n') {
        body.push('\n');
    }
    atomic_write(&conf, body.as_bytes())?;
    Ok(" — selected it in btop.conf".to_string())
}

fn apply_btop(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = btop_theme_path()?;
    let body = btop_theme(theme);
    if dry_run {
        return Ok(format!(
            "btop: would write {} bytes to {}",
            body.len(),
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    atomic_write(&path, body.as_bytes())?;
    let selected = set_btop_theme_pref()?;
    Ok(format!("btop: wrote {}{selected}", path.display()))
}

fn apply_bat(theme: &Theme, dry_run: bool) -> Result<String> {
    let path = bat_theme_path()?;
    let body = bat_tmtheme(theme);
    if dry_run {
        return Ok(format!(
            "bat: would write {} bytes to {} (+ bat cache --build if changed)",
            body.len(),
            path.display()
        ));
    }
    let unchanged = fs::read_to_string(&path)
        .map(|cur| cur == body)
        .unwrap_or(false);
    if unchanged {
        return Ok(format!("bat: unchanged ({})", path.display()));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("mkdir {}", parent.display()))?;
    }
    atomic_write(&path, body.as_bytes())?;
    let rebuilt = match Command::new("bat").args(["cache", "--build"]).output() {
        Ok(o) if o.status.success() => "cache rebuilt",
        Ok(_) => "cache rebuild failed (delta keeps the old theme)",
        Err(_) => "bat not found (theme written, cache not rebuilt)",
    };
    Ok(format!("bat: wrote {} — {rebuilt}", path.display()))
}

fn bat_tmtheme(theme: &Theme) -> String {
    // base16 role mapping so it reads right for any wallpaper: red variables/
    // tags, orange numbers/constants, yellow types, green strings, cyan
    // support/regex, blue functions, purple keywords, dim comments.
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>name</key>
	<string>grogu</string>
	<key>settings</key>
	<array>
		<dict><key>settings</key><dict>
			<key>background</key><string>{bg}</string>
			<key>foreground</key><string>{fg}</string>
			<key>caret</key><string>{fg}</string>
			<key>selection</key><string>{bg_hl}</string>
			<key>lineHighlight</key><string>{bg_hl}</string>
		</dict></dict>
		<dict><key>scope</key><string>comment, punctuation.definition.comment</string><key>settings</key><dict><key>foreground</key><string>{dim}</string></dict></dict>
		<dict><key>scope</key><string>string, markup.inserted, markup.quote</string><key>settings</key><dict><key>foreground</key><string>{green}</string></dict></dict>
		<dict><key>scope</key><string>constant.numeric, constant.language, constant.character, markup.link</string><key>settings</key><dict><key>foreground</key><string>{orange}</string></dict></dict>
		<dict><key>scope</key><string>entity.name.type, entity.name.class, support.type, support.class, markup.bold</string><key>settings</key><dict><key>foreground</key><string>{yellow}</string></dict></dict>
		<dict><key>scope</key><string>variable, variable.parameter, entity.name.tag, markup.deleted</string><key>settings</key><dict><key>foreground</key><string>{red}</string></dict></dict>
		<dict><key>scope</key><string>support.function, string.regexp, constant.character.escape</string><key>settings</key><dict><key>foreground</key><string>{cyan}</string></dict></dict>
		<dict><key>scope</key><string>entity.name.function, support.function.builtin, meta.function-call entity.name.function</string><key>settings</key><dict><key>foreground</key><string>{blue}</string></dict></dict>
		<dict><key>scope</key><string>keyword, storage, storage.type, keyword.control, keyword.operator</string><key>settings</key><dict><key>foreground</key><string>{purple}</string></dict></dict>
	</array>
</dict>
</plist>
"##,
        bg = theme.bg,
        fg = theme.fg,
        bg_hl = theme.bg_hl,
        dim = theme.dim,
        green = theme.green,
        orange = theme.orange,
        yellow = theme.yellow,
        red = theme.red,
        cyan = theme.cyan,
        blue = theme.blue,
        purple = theme.purple,
    )
}

fn apply_fastfetch(theme: &Theme, dry_run: bool) -> Result<String> {
    let src = xdg_config()?.join("fastfetch/thanatos-torch-braille.txt");
    if !src.exists() {
        return Ok(format!(
            "fastfetch: skipped (no {} to recolour)",
            src.display()
        ));
    }
    let out = xdg_config()?.join("fastfetch/grogu-logo.txt");
    let body = fs::read_to_string(&src).with_context(|| format!("read {}", src.display()))?;
    let painted = recolor_logo(&body, theme);
    if dry_run {
        return Ok(format!(
            "fastfetch: would recolour the torch logo -> {} ({} bytes)",
            out.display(),
            painted.len()
        ));
    }
    if let Some(p) = out.parent() {
        fs::create_dir_all(p).with_context(|| format!("mkdir {}", p.display()))?;
    }
    atomic_write(&out, painted.as_bytes())?;
    Ok(format!(
        "fastfetch: recoloured the torch logo -> {}",
        out.display()
    ))
}

/// Recolour fastfetch's braille torch to the wallpaper's vivid hue: every
/// `ESC[38;2;r;g;bm` glyph keeps its Lab lightness and chroma but takes the hue
/// of `theme.dominant` (the wallpaper's main colour by area), so the torch
/// tracks the wallpaper instead of staying a fixed crimson.
fn recolor_logo(src: &str, theme: &Theme) -> String {
    let target = if theme.dominant.is_empty() {
        theme.orange.as_str()
    } else {
        theme.dominant.as_str()
    };
    let (ua, ub) = {
        let lab = hex_to_lab(target);
        let c = (lab.a * lab.a + lab.b * lab.b).sqrt();
        if c < 1e-3 {
            (1.0, 0.0)
        } else {
            (lab.a / c, lab.b / c)
        }
    };
    const MARK: &str = "\u{1b}[38;2;";
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find(MARK) {
        out.push_str(&rest[..i]);
        out.push_str(MARK);
        rest = &rest[i + MARK.len()..];
        if let Some(m) = rest.find('m') {
            let nums: Vec<&str> = rest[..m].split(';').collect();
            if let [r, g, b] = nums.as_slice() {
                if let (Ok(r), Ok(g), Ok(b)) = (r.parse::<u8>(), g.parse::<u8>(), b.parse::<u8>()) {
                    let lab: Lab = Srgb::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
                        .into_color();
                    let chroma = (lab.a * lab.a + lab.b * lab.b).sqrt();
                    let (nr, ng, nb) = lab_to_rgb255(Lab::new(lab.l, chroma * ua, chroma * ub));
                    out.push_str(&format!("{nr};{ng};{nb}"));
                } else {
                    out.push_str(&rest[..m]);
                }
            } else {
                out.push_str(&rest[..m]);
            }
            out.push('m');
            rest = &rest[m + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn hex_to_lab(hex: &str) -> Lab {
    let h = hex.trim_start_matches('#');
    if h.len() >= 6 {
        let v = |a: usize, b: usize| u8::from_str_radix(&h[a..b], 16).unwrap_or(0) as f32 / 255.0;
        Srgb::new(v(0, 2), v(2, 4), v(4, 6)).into_color()
    } else {
        Lab::new(60.0, 40.0, 20.0)
    }
}

fn lab_to_rgb255(c: Lab) -> (u8, u8, u8) {
    let rgb: Srgb = Srgb::from_color(c);
    (
        (rgb.red.clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb.green.clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb.blue.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Sync the SDDM noctalia greeter to the current theme: copy the
/// wallpaper into `Assets/background.png` (mirrors the desktop) AND
/// patch the `m*` color keys in `theme.conf` (re-skins the login
/// screen). Honours the dotfiles' file-perm setup — `background.png`
/// is fool-owned 644 in a root-owned dir; `theme.conf` is root-owned
/// mode 666. Both allow `O_TRUNC|O_WRONLY` opens without sudo (the
/// parent dir is never modified, only file contents). Each step
/// skips with a message instead of aborting if its file is missing
/// or not writable, so a partial install doesn't break the wider
/// apply.
fn apply_sddm_greeter(
    theme: &Theme,
    wallpaper: Option<&Path>,
    dry_run: bool,
) -> Result<Vec<String>> {
    Ok(vec![
        write_sddm_greeter_bg(wallpaper, dry_run)?,
        write_sddm_greeter_colors(theme, dry_run)?,
    ])
}

/// How to report a greeter file that will not open for writing. A permission
/// error means the file is deliberately locked — a root-owned, read-only login
/// screen (e.g. a "pinned" greeter an admin froze) — so grogu respects it and
/// skips quietly, with no "fix" nag: changing the perms would undo the lock,
/// and this fires on every wallpaper change. Any other error is unexpected and
/// shown in full.
fn greeter_skip(what: &str, path: &Path, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        format!(
            "sddm-greeter {what}: skipped ({} is read-only — login screen left unchanged; make it writable to let grogu theme it)",
            path.display()
        )
    } else {
        format!(
            "sddm-greeter {what}: skipped — can't write {} ({e})",
            path.display()
        )
    }
}

fn write_sddm_greeter_bg(wallpaper: Option<&Path>, dry_run: bool) -> Result<String> {
    let Some(src) = wallpaper else {
        return Ok("sddm-greeter bg: skipped (no wallpaper — only updates with --extract)".into());
    };
    let dst = sddm_greeter_bg_path();
    if !dst.exists() {
        return Ok(format!(
            "sddm-greeter bg: skipped ({} not found — noctalia greeter theme not installed)",
            dst.display()
        ));
    }
    if dry_run {
        return Ok(format!(
            "sddm-greeter bg: would copy {} -> {}",
            src.display(),
            dst.display()
        ));
    }
    let bytes = fs::read(src).with_context(|| format!("read wallpaper {}", src.display()))?;
    let mut f = match fs::OpenOptions::new().write(true).truncate(true).open(&dst) {
        Ok(f) => f,
        Err(e) => return Ok(greeter_skip("bg", &dst, &e)),
    };
    use std::io::Write;
    f.write_all(&bytes)
        .with_context(|| format!("write {}", dst.display()))?;
    f.sync_all()
        .with_context(|| format!("fsync {}", dst.display()))?;
    Ok(format!(
        "sddm-greeter bg: wrote {} bytes to {} (from {})",
        bytes.len(),
        dst.display(),
        src.display()
    ))
}

fn write_sddm_greeter_colors(theme: &Theme, dry_run: bool) -> Result<String> {
    let dst = sddm_greeter_conf_path();
    if !dst.exists() {
        return Ok(format!(
            "sddm-greeter colors: skipped ({} not found — noctalia greeter theme not installed)",
            dst.display()
        ));
    }
    let existing = fs::read_to_string(&dst).with_context(|| format!("read {}", dst.display()))?;
    let colors = noctalia_m_colors(theme);
    let patched = patch_theme_conf(&existing, &colors);
    if patched == existing {
        return Ok(format!(
            "sddm-greeter colors: unchanged ({})",
            dst.display()
        ));
    }
    if dry_run {
        return Ok(format!(
            "sddm-greeter colors: would patch {} m* keys in {}",
            colors.as_object().map(|m| m.len()).unwrap_or(0),
            dst.display()
        ));
    }
    let mut f = match fs::OpenOptions::new().write(true).truncate(true).open(&dst) {
        Ok(f) => f,
        Err(e) => return Ok(greeter_skip("colors", &dst, &e)),
    };
    use std::io::Write;
    f.write_all(patched.as_bytes())
        .with_context(|| format!("write {}", dst.display()))?;
    f.sync_all()
        .with_context(|| format!("fsync {}", dst.display()))?;
    Ok(format!(
        "sddm-greeter colors: patched {} m* keys in {}",
        colors.as_object().map(|m| m.len()).unwrap_or(0),
        dst.display()
    ))
}

/// The most saturated of the eight chromatic accents, as a `#`-stripped hex.
/// Backlight-friendly (the accents are already clamped to a readable
/// lightness) and tracks the wallpaper's dominant colour.
/// Drive the ASUS Aura LEDs with a `static` single-colour effect. For an
/// extracted palette the colour is the wallpaper's most saturated cluster
/// (`Theme.dominant`, backlight-clamped), so the keyboard follows the image's
/// most vivid real colour and changes between wallpapers — the most-populous
/// cluster is usually a shared background, and the hue-normalised accents look
/// alike across a palette, which is why earlier tries looked static. Predefined
/// palettes have no extracted colour, so they fall back to the most vivid
/// accent (highest RGB saturation of the eight).
///
/// Targets the keyboard (the default zone) and both lightbar zones
/// (`lightbar-left`/`lightbar-right`), each independently, so a ROG model with
/// a front RGB bar (or the Flow Z13's lightbar, where firmware/asusd expose it)
/// gets the colour too. Most decks are keyboard-only.
///
/// `static` specifically: the animated/two-colour effects (breathe, pulse,
/// comet, …) are `NotSupported` on this keyboard's controller, and the rainbow
/// effects ignore the palette — `static` is the only one that both works and
/// follows the theme colour.
///
/// Every target is best-effort: a missing `asusctl`, a stopped `asusd`, or a
/// zone/effect the hardware lacks is a skip, never a failure of the apply. asusd
/// prints a `NotSupported` message but still exits 0, so that case is detected
/// from the output text rather than the exit status.
fn apply_kbd(theme: &Theme, dry_run: bool) -> Result<String> {
    // Extracted themes carry the wallpaper's main colour by area (theme.dominant,
    // backlight-clamped) — so the keyboard matches the wallpaper's own colour.
    // Predefined themes and --color have no wallpaper, so fall back to the UI
    // accent (the thanatos crimson, or the --color seed).
    let colour = if theme.dominant.is_empty() {
        theme.accent.trim_start_matches('#')
    } else {
        theme.dominant.trim_start_matches('#')
    };
    // (label, zone-arg); None = the default (keyboard) zone.
    let targets: [(&str, Option<&str>); 3] = [
        ("keyboard", None),
        ("lightbar-left", Some("lightbar-left")),
        ("lightbar-right", Some("lightbar-right")),
    ];
    let mut lines: Vec<String> = targets
        .iter()
        .map(|(label, zone)| aura_static(label, colour, *zone, dry_run))
        .collect();
    lines.push(z13ctl_lightbar(colour, dry_run));
    Ok(lines.join("\n  "))
}

/// The Flow Z13's lightbar through `z13ctl`, best-effort. asusd reports that
/// bar's zones as not supported (2025 GZ302), while z13ctl drives it directly,
/// so both are tried and whichever the machine has takes the colour.
fn z13ctl_lightbar(colour: &str, dry_run: bool) -> String {
    let args = [
        "--device", "lightbar", "apply", "--mode", "static", "--color", colour,
    ];
    if dry_run {
        return format!("kbd lightbar: would run `z13ctl {}`", args.join(" "));
    }
    match Command::new("z13ctl").args(args).output() {
        Ok(out) if out.status.success() => format!("kbd lightbar: static {colour} (z13ctl)"),
        Ok(out) => format!(
            "kbd lightbar: skipped — z13ctl: {}",
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .next()
                .unwrap_or("failed")
        ),
        Err(_) => "kbd lightbar: skipped (z13ctl not installed)".to_string(),
    }
}

/// One `asusctl aura effect static` for a single zone, best-effort. Returns a
/// one-line report; never errors, so one missing zone can't abort the apply.
fn aura_static(label: &str, colour: &str, zone: Option<&str>, dry_run: bool) -> String {
    let mut args = vec!["aura", "effect", "static", "-c", colour];
    if let Some(z) = zone {
        args.push("--zone");
        args.push(z);
    }
    if dry_run {
        return format!("kbd {label}: would run `asusctl {}`", args.join(" "));
    }
    match Command::new("asusctl").args(&args).output() {
        Ok(out) => {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            if text.to_lowercase().contains("not supported") {
                format!("kbd {label}: skipped (not supported on this hardware)")
            } else if out.status.success() {
                format!("kbd {label}: static {colour}")
            } else {
                format!(
                    "kbd {label}: skipped — asusctl exited {} (is asusd running?)",
                    out.status
                )
            }
        }
        Err(e) => format!("kbd {label}: skipped (asusctl not available: {e})"),
    }
}

/// Rewrite an SDDM theme.conf preserving every line except `mFoo=...`
/// pairs whose key appears in `colors`. Non-`m*` keys, comments, blank
/// lines, and unknown `m*` keys are passed through verbatim. Lines
/// without `=` (comments, blanks) are also untouched.
fn patch_theme_conf(existing: &str, colors: &Value) -> String {
    let colors_obj = match colors.as_object() {
        Some(o) => o,
        None => return existing.to_string(),
    };
    let mut out: Vec<String> = Vec::with_capacity(existing.lines().count());
    for line in existing.lines() {
        if let Some(eq) = line.find('=') {
            let key = line[..eq].trim();
            if let Some(v) = colors_obj.get(key).and_then(|x| x.as_str()) {
                out.push(format!("{key}={v}"));
                continue;
            }
        }
        out.push(line.to_string());
    }
    let mut result = out.join("\n");
    if existing.ends_with('\n') {
        result.push('\n');
    }
    result
}

// -------- v2: palette extraction from a wallpaper image --------

use kmeans_colors::{get_kmeans_hamerly, Kmeans, Sort};
use palette::{cast::from_component_slice, FromColor, Hsv, IntoColor, Lab, Srgb};
use std::path::Path;

/// Decide which wallpaper to extract from. Precedence:
/// 1. Explicit `--extract PATH` argument
/// 2. `$GROGU_WALLPAPER` env var (intended for Noctalia hook invocation)
/// 3. The running Noctalia (`noctalia msg wallpaper-get`)
fn resolve_wallpaper(explicit: Option<&str>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        let pb = PathBuf::from(p);
        if !pb.exists() {
            return Err(anyhow!("wallpaper does not exist: {}", pb.display()));
        }
        return Ok(pb);
    }
    if let Some(p) = std::env::var_os("GROGU_WALLPAPER") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Ok(pb);
        }
    }
    let out = Command::new("noctalia")
        .args(["msg", "wallpaper-get"])
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => wallpaper_from_msg(&String::from_utf8_lossy(&o.stdout))
            .ok_or_else(|| {
                anyhow!("Noctalia names no wallpaper file — set $GROGU_WALLPAPER or pass --extract PATH")
            }),
        _ => Err(anyhow!(
            "no wallpaper given, and no running Noctalia to ask.\n\
             pass a path: `grogu apply --extract /path/to/wallpaper.jpg`"
        )),
    }
}

/// `noctalia msg wallpaper-get` prints the wallpaper's path on one line.
fn wallpaper_from_msg(out: &str) -> Option<PathBuf> {
    let p = PathBuf::from(out.trim());
    p.is_file().then_some(p)
}

const EXTRACT_K: usize = 16;
const EXTRACT_MAX_ITER: usize = 20;
const EXTRACT_SAMPLE_DIM: u32 = 256;
/// Floor on an extracted accent's Lab chroma. Below it, `pick_accent` scales
/// the colour up (keeping its hue) so accents stay vivid instead of muddy even
/// when the nearest wallpaper cluster is near-grey. Kept under the blend target
/// radius (45) so genuinely vivid clusters pass through untouched.
const MIN_ACCENT_CHROMA: f32 = 30.0;
/// Floor on a cluster's Lab chroma for it to count as the wallpaper's "main
/// colour by area" (the keyboard backlight). Clusters below it are near-grey
/// or near-black — a dark background or shadow — and are skipped so the LED
/// takes the most prominent *coloured* region instead.
const MAIN_COLOUR_MIN_CHROMA: f32 = 15.0;
/// Saturation floor for the keyboard LED colour (see `backlight_hex`): a
/// muted wallpaper colour still has to read as a colour on an LED, which
/// washes out toward white far sooner than a screen does.
const BACKLIGHT_MIN_SATURATION: f32 = 0.65;
/// Saturation floor for the UI accent taken from the wallpaper (`ui_accent`),
/// so a near-grey main colour still gives an accent that reads as a colour.
const ACCENT_MIN_SATURATION: f32 = 0.45;
/// Lightness ceiling for the "main colour by area" (the keyboard backlight).
/// Clusters above it are near-white — light text or a pale wash — and are
/// skipped so they don't outscore a wallpaper's actual accent on area×chroma.
const MAIN_COLOUR_MAX_L: f32 = 85.0;

/// The wallpaper's main colour, scored by area weighted by saturation. Among
/// clusters that are actually colourful (chroma ≥ `MAIN_COLOUR_MIN_CHROMA`) and
/// not near-white (L ≤ `MAIN_COLOUR_MAX_L`), the winner maximises
/// area × chroma. This picks a large coloured background when there is one
/// (e.g. the reaper wallpapers) yet still finds a small vivid logo over a
/// shared neutral background (e.g. the amdgruv set), where plain "most
/// populous" would always land on the shared background or its light text.
/// Falls back to the most saturated cluster, then a neutral grey, for an
/// essentially colourless image. `clusters` is (area fraction, Lab).
fn main_colour_by_area(clusters: &[(f32, Lab)]) -> Lab {
    let chroma = |c: &Lab| (c.a * c.a + c.b * c.b).sqrt();
    clusters
        .iter()
        .filter(|(_, c)| chroma(c) >= MAIN_COLOUR_MIN_CHROMA && c.l <= MAIN_COLOUR_MAX_L)
        .max_by(|(pa, ca), (pb, cb)| {
            (pa * chroma(ca))
                .partial_cmp(&(pb * chroma(cb)))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|&(_, c)| c)
        .or_else(|| {
            clusters.iter().map(|&(_, c)| c).max_by(|x, y| {
                chroma(x)
                    .partial_cmp(&chroma(y))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        })
        .unwrap_or_else(|| Lab::new(60.0, 0.0, 0.0))
}

/// Extract a Theme from a wallpaper image via k-means clustering in
/// Lab colour space. Role assignment is heuristic; values are clamped
/// so terminals stay readable regardless of how dark/light the input is.
fn extract_palette(path: &Path) -> Result<Theme> {
    let img = image::open(path).with_context(|| format!("open {}", path.display()))?;
    let thumb = img
        .thumbnail(EXTRACT_SAMPLE_DIM, EXTRACT_SAMPLE_DIM)
        .to_rgb8();
    let rgb = thumb.into_raw();
    let srgb: &[Srgb<u8>] = from_component_slice(&rgb);
    let lab: Vec<Lab> = srgb
        .iter()
        .map(|p| p.into_format::<f32>().into_color())
        .collect();

    // Run k-means a few times with different seeds; keep the result
    // with the lowest "score" (within-cluster variance).
    let mut best: Option<Kmeans<Lab>> = None;
    for seed in [0u64, 1, 2] {
        let run = get_kmeans_hamerly(EXTRACT_K, EXTRACT_MAX_ITER, 5.0, false, &lab, seed);
        best = Some(match best.take() {
            Some(prev) if prev.score <= run.score => prev,
            _ => run,
        });
    }
    let run = best.ok_or_else(|| anyhow!("k-means returned no result"))?;
    let sorted = Lab::sort_indexed_colors(&run.centroids, &run.indices);
    let centroids: Vec<Lab> = sorted.iter().map(|c| c.centroid).collect();

    let mut by_l = centroids.clone();
    by_l.sort_by(|a, b| a.l.partial_cmp(&b.l).unwrap_or(std::cmp::Ordering::Equal));

    // Pin a usable bg/fg even if the wallpaper is uniformly light or
    // dark — terminals need contrast.
    let bg_lab = clamp_lightness(by_l[0], 6.0, 14.0);
    let bg_hl_lab = clamp_lightness(by_l.get(1).copied().unwrap_or(by_l[0]), 18.0, 28.0);
    // fg/light_fg floors raised for crisper text contrast against the dark bg:
    // the lightest cluster often sits near the old 78 floor, leaving text a
    // muted grey, so pin it brighter (84+) for punch without going harsh white.
    let fg_lab = clamp_lightness(*by_l.last().unwrap(), 84.0, 95.0);
    let light_fg_lab = clamp_lightness(
        by_l.get(by_l.len().saturating_sub(2))
            .copied()
            .unwrap_or(fg_lab),
        71.0,
        87.0,
    );
    let dim_lab = by_l
        .get(by_l.len() / 4)
        .copied()
        .map(|c| clamp_lightness(c, 28.0, 45.0))
        .unwrap_or(bg_hl_lab);

    let mid: Vec<Lab> = by_l
        .iter()
        .filter(|c| c.l > 25.0 && c.l < 75.0)
        .copied()
        .collect();
    let accent_pool: Vec<Lab> = if mid.len() >= 3 {
        mid
    } else {
        centroids.clone()
    };

    let red = pick_accent(&accent_pool, 25.0);
    let orange = pick_accent(&accent_pool, 45.0);
    let yellow = pick_accent(&accent_pool, 80.0);
    let green = pick_accent(&accent_pool, 130.0);
    let cyan = pick_accent(&accent_pool, 180.0);
    let blue = pick_accent(&accent_pool, 230.0);
    let purple = pick_accent(&accent_pool, 290.0);
    let magenta = pick_accent(&accent_pool, 330.0);

    let black_lab = Lab::new(bg_lab.l * 0.5, bg_lab.a, bg_lab.b);

    // The keyboard colour (see apply_kbd): the wallpaper's main colour, picked
    // by area weighted by saturation — see main_colour_by_area.
    let by_area: Vec<(f32, Lab)> = sorted.iter().map(|c| (c.percentage, c.centroid)).collect();
    let main = main_colour_by_area(&by_area);
    let dominant = backlight_hex(main);

    let t = Theme {
        slug: "grogu-extracted".into(),
        extracted: true,
        dominant,
        bg: lab_to_hex(bg_lab),
        bg_hl: lab_to_hex(bg_hl_lab),
        fg: lab_to_hex(fg_lab),
        dim: lab_to_hex(dim_lab),
        black: lab_to_hex(black_lab),
        light_fg: lab_to_hex(light_fg_lab),
        red: lab_to_hex(red),
        green: lab_to_hex(green),
        yellow: lab_to_hex(yellow),
        blue: lab_to_hex(blue),
        purple: lab_to_hex(purple),
        cyan: lab_to_hex(cyan),
        orange: lab_to_hex(orange),
        magenta: lab_to_hex(magenta),
        bright_red: lab_to_hex(brighten(red)),
        bright_green: lab_to_hex(brighten(green)),
        bright_yellow: lab_to_hex(brighten(yellow)),
        bright_blue: lab_to_hex(brighten(blue)),
        bright_purple: lab_to_hex(brighten(purple)),
        bright_cyan: lab_to_hex(brighten(cyan)),
        // The UI accent is the wallpaper's own main colour, so the bar, the
        // focus ring and the keyboard all show the colour the image is made of.
        // (It used to be the palette's blue: a hue grogu steers toward 230°
        // whatever the wallpaper, which put a cyan bar over a crimson image.)
        accent: lab_to_hex(ui_accent(main)),
    };
    Ok(t)
}

fn clamp_lightness(c: Lab, min_l: f32, max_l: f32) -> Lab {
    let l = c.l.clamp(min_l, max_l);
    Lab::new(l, c.a, c.b)
}

/// Bright variant of an accent: same hue and chroma, lightness raised.
/// Accents come out of `pick_accent` with L in 55–75, so brights land
/// in 67–87 and stay visually distinct from their normal counterpart.
fn brighten(c: Lab) -> Lab {
    Lab::new((c.l + 12.0).min(87.0), c.a, c.b)
}

/// Pick the cluster whose hue is closest to `target_hue_deg`, then
/// pull its chroma toward the target — strongly when the wallpaper
/// lacks that hue (otherwise red/yellow/green/cyan/blue/purple all
/// collapse to the same colour on monochromatic wallpapers).
fn pick_accent(pool: &[Lab], target_hue_deg: f32) -> Lab {
    let pick = pool
        .iter()
        .min_by(|a, b| {
            let da = hue_distance(lab_hue_deg(**a), target_hue_deg);
            let db = hue_distance(lab_hue_deg(**b), target_hue_deg);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .copied()
        .unwrap_or(Lab::new(60.0, 0.0, 0.0));
    let hue_dist = hue_distance(lab_hue_deg(pick), target_hue_deg);
    let chroma = (pick.a * pick.a + pick.b * pick.b).sqrt();
    // Aggressive blend when the wallpaper doesn't naturally have this
    // hue, mild blend when chroma is low, none when the match is good.
    let blend = if hue_dist > 45.0 {
        0.75
    } else if hue_dist > 20.0 {
        0.45
    } else if chroma < 25.0 {
        0.4
    } else {
        0.0
    };
    let target_rad = target_hue_deg.to_radians();
    let target_a = target_rad.cos() * 45.0;
    let target_b = target_rad.sin() * 45.0;
    let a = pick.a * (1.0 - blend) + target_a * blend;
    let b = pick.b * (1.0 - blend) + target_b * blend;
    let l = pick.l.clamp(55.0, 75.0);
    // Never emit a muddy accent: lift the chroma to the floor (preserving the
    // hue the blend settled on), or — if the result has no hue at all — fall
    // back to a vivid colour in the target hue's direction.
    let chroma = (a * a + b * b).sqrt();
    let (a, b) = if chroma < 1e-3 {
        let r = target_hue_deg.to_radians();
        (r.cos() * MIN_ACCENT_CHROMA, r.sin() * MIN_ACCENT_CHROMA)
    } else if chroma < MIN_ACCENT_CHROMA {
        let s = MIN_ACCENT_CHROMA / chroma;
        (a * s, b * s)
    } else {
        (a, b)
    };
    Lab::new(l, a, b)
}

fn lab_hue_deg(c: Lab) -> f32 {
    let h = c.b.atan2(c.a).to_degrees();
    if h < 0.0 {
        h + 360.0
    } else {
        h
    }
}

fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).abs() % 360.0;
    d.min(360.0 - d)
}

/// A colour fit for an LED backlight: the given hue at full value, at least
/// `BACKLIGHT_MIN_SATURATION` saturated, so a dark or muted main colour still
/// shows as that colour, well lit, on the keys.
fn backlight_hex(c: Lab) -> String {
    // An LED's brightness is its own; what the colour value has to carry is
    // the hue. So keep the wallpaper's hue, drive the value to full and hold
    // the saturation up. (This used to raise Lab lightness to 70-88, which in
    // sRGB can only be reached by adding white: crimson came out pink.)
    let rgb: Srgb = Srgb::from_color(c);
    let mut hsv = Hsv::from_color(rgb);
    hsv.value = 1.0;
    hsv.saturation = hsv.saturation.max(BACKLIGHT_MIN_SATURATION);
    let out: Srgb<u8> = Srgb::from_color(hsv).into_format();
    format!("#{:02x}{:02x}{:02x}", out.red, out.green, out.blue)
}

/// The wallpaper's main colour as a UI accent: its hue and saturation, with
/// the brightness brought into the band that reads on the dark background
/// without glaring. Done in HSV, not Lab lightness: a dark crimson lifted in
/// Lab keeps its small chroma and turns dusty, where lifting its value keeps
/// it crimson.
fn ui_accent(main: Lab) -> Lab {
    let rgb: Srgb = Srgb::from_color(main);
    let mut hsv = Hsv::from_color(rgb);
    hsv.value = hsv.value.clamp(0.68, 0.90);
    hsv.saturation = hsv.saturation.max(ACCENT_MIN_SATURATION);
    Lab::from_color(Srgb::from_color(hsv))
}

fn lab_to_hex(c: Lab) -> String {
    let rgb: Srgb = Srgb::from_color(c);
    let r = (rgb.red.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgb.green.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgb.blue.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn print_theme(t: &Theme) {
    println!("slug:     {}", t.slug);
    println!("extracted: {}", t.extracted);
    println!("bg        {}", t.bg);
    println!("bg_hl     {}", t.bg_hl);
    println!("fg        {}", t.fg);
    println!("light_fg  {}", t.light_fg);
    println!("dim       {}", t.dim);
    println!("black     {}", t.black);
    println!("red       {}", t.red);
    println!("green     {}", t.green);
    println!("yellow    {}", t.yellow);
    println!("blue      {}", t.blue);
    println!("purple    {}", t.purple);
    println!("cyan      {}", t.cyan);
    println!("orange    {}", t.orange);
    println!("magenta   {}", t.magenta);
    println!("br.red    {}", t.bright_red);
    println!("br.green  {}", t.bright_green);
    println!("br.yellow {}", t.bright_yellow);
    println!("br.blue   {}", t.bright_blue);
    println!("br.purple {}", t.bright_purple);
    println!("br.cyan   {}", t.bright_cyan);
}

// -------- live-reload helpers --------

fn reload_live_apps() -> Vec<String> {
    vec![
        signal_summary("kitty", reload_signal("kitty", libc::SIGUSR1)),
        signal_summary("teleia", reload_signal("teleia", libc::SIGUSR1)),
        reload_tmux(),
    ]
}

fn signal_summary(name: &str, count: usize) -> String {
    if count == 0 {
        format!("reload: {name} not running, skipped")
    } else {
        format!("reload: SIGUSR1 → {count} {name} process(es)")
    }
}

fn reload_signal(name: &str, sig: i32) -> usize {
    let entries = match fs::read_dir("/proc") {
        Ok(e) => e,
        Err(_) => return 0,
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let pid: i32 = match entry.file_name().to_string_lossy().parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let comm = match fs::read_to_string(entry.path().join("comm")) {
            Ok(s) => s,
            Err(_) => continue,
        };
        if comm.trim() == name && unsafe { libc::kill(pid, sig) } == 0 {
            count += 1;
        }
    }
    count
}

fn reload_tmux() -> String {
    let path = match tmux_path() {
        Ok(p) => p,
        Err(e) => return format!("reload: tmux skipped ({e})"),
    };
    let has_server = std::process::Command::new("tmux")
        .arg("ls")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !has_server {
        return "reload: tmux server not running, skipped".into();
    }
    let status = std::process::Command::new("tmux")
        .arg("source-file")
        .arg(&path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    match status {
        Ok(s) if s.success() => format!("reload: tmux source-file {}", path.display()),
        Ok(s) => format!("reload: tmux source-file exited {s}"),
        Err(e) => format!("reload: tmux source-file failed ({e})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_extract_and_color_are_mutually_exclusive() {
        use clap::Parser;
        for args in [
            ["--theme", "dracula", "--extract"],
            ["--theme", "dracula", "--color=b01624"],
            ["--extract", "--color=b01624", "--dry-run"],
        ] {
            let all = ["grogu", "apply"].into_iter().chain(args);
            assert!(Cli::try_parse_from(all).is_err(), "{args:?} was accepted");
        }
        assert!(Cli::try_parse_from(["grogu", "apply", "--theme", "dracula"]).is_ok());
        assert!(Cli::try_parse_from(["grogu", "apply", "--extract"]).is_ok());
    }
    use serde_json::json;

    #[test]
    fn only_is_a_whitelist_that_overrides_the_no_flags() {
        let only = vec!["sddm".to_string()];
        // the named target runs even when its own --no-* said skip
        assert!(!skip_target(&only, "sddm", true));
        // everything else is skipped even though its --no-* said run
        assert!(skip_target(&only, "noctalia", false));
        assert!(skip_target(&only, "fastfetch", false));
    }

    #[test]
    fn without_only_the_no_flag_decides() {
        assert!(skip_target(&[], "sddm", true), "no --only: --no-sddm skips");
        assert!(
            !skip_target(&[], "sddm", false),
            "no --only, no --no-sddm: runs"
        );
    }

    #[test]
    fn only_multiple_targets_all_run() {
        let only = vec!["sddm".to_string(), "fastfetch".to_string()];
        assert!(!skip_target(&only, "sddm", false));
        assert!(!skip_target(&only, "fastfetch", false));
        assert!(skip_target(&only, "niri", false));
    }

    #[test]
    fn target_names_are_stable_and_complete() {
        // --only validates against TARGETS and its help lists the same names;
        // this pins the count so a new apply_* target isn't forgotten here.
        assert_eq!(TARGETS.len(), 17);
        assert!(TARGETS.contains(&"hypr"));
        assert!(TARGETS.contains(&"sddm"));
        assert!(TARGETS.contains(&"bat"));
        assert!(TARGETS.contains(&"btop"));
    }

    #[test]
    fn hypr_sets_the_active_border_to_the_accent() {
        let t = find_predefined("thanatos").unwrap();
        assert_eq!(
            hypr_border_lua(&t),
            r#"hl.config({ general = { col = { active_border = "rgba(b01624ff)" } } })"#
        );
    }

    /// (red, green, blue) of a `#rrggbb` string.
    fn channels(hex: &str) -> (u8, u8, u8) {
        let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
        ((n >> 16) as u8, (n >> 8) as u8, n as u8)
    }

    #[test]
    fn a_dark_crimson_stays_crimson_on_the_led_and_in_the_ui() {
        // The reaper wallpaper's main cluster: dark, saturated red.
        let crimson: Lab = Srgb::new(0x6a_u8, 0x12, 0x1c)
            .into_format::<f32>()
            .into_color();
        // LED: full brightness, and still red -- not the pink a Lab-lightness
        // lift produced (#f19090 had green and blue at 0x90).
        let (r, g, b) = channels(&backlight_hex(crimson));
        assert_eq!(r, 0xff);
        assert!(g < 0x60 && b < 0x60, "washed out: {r:02x}{g:02x}{b:02x}");
        // UI accent: bright enough to read, same hue, not the palette's blue.
        let (r, g, b) = channels(&lab_to_hex(ui_accent(crimson)));
        assert!(r >= 0xa0, "too dark to read: {r:02x}{g:02x}{b:02x}");
        assert!(g < r / 2 && b < r / 2, "not crimson: {r:02x}{g:02x}{b:02x}");
    }

    #[test]
    fn a_grey_main_colour_still_gives_coloured_output() {
        let grey: Lab = Srgb::new(0x80_u8, 0x7c, 0x78)
            .into_format::<f32>()
            .into_color();
        for hex in [backlight_hex(grey), lab_to_hex(ui_accent(grey))] {
            let (r, g, b) = channels(&hex);
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            assert!(max - min > 0x40, "{hex} reads as grey");
        }
    }

    #[test]
    fn recolor_swaps_only_the_recognised_palette_hexes() {
        let t = find_predefined("tokyo-night").unwrap();
        // starship-style (#rrggbb) + fuzzel-style (bare rrggbbaa), plus an
        // in-between shade with no palette slot that must survive untouched.
        let src = "bg=#151314 accent=#f73743 mid=#7a2d33\nfz=151314bb bd=f73743cc\n";
        let out = recolor_from_palette(src, &t);
        let bg = t.bg.trim_start_matches('#');
        let accent = t.orange.trim_start_matches('#');
        assert!(out.contains(&format!("bg=#{bg}")), "bg not swapped: {out}");
        assert!(out.contains(&format!("accent=#{accent}")), "accent: {out}");
        assert!(out.contains(&format!("fz={bg}bb")), "alpha lost: {out}");
        assert!(out.contains(&format!("bd={accent}cc")), "alpha lost: {out}");
        assert!(
            out.contains("mid=#7a2d33"),
            "unrecognised shade changed: {out}"
        );
        // tokyo-night is not the torch, so something actually changed.
        assert_ne!(out, src);
    }

    #[test]
    fn bat_tmtheme_is_palette_driven_and_well_formed() {
        let t = find_predefined("tokyo-night").unwrap();
        let x = bat_tmtheme(&t);
        assert!(x.starts_with("<?xml"));
        assert!(x.contains(&t.bg) && x.contains(&t.purple) && x.contains(&t.green));
        assert_eq!(x.matches("<dict>").count(), x.matches("</dict>").count());
    }

    #[test]
    fn recolor_logo_shifts_hue_to_the_dominant() {
        let mut t = find_predefined("tokyo-night").unwrap();
        t.dominant = "#2fbf4f".into(); // a green target
                                       // a crimson glyph, then the glyph char and a reset
        let out = recolor_logo("\u{1b}[38;2;247;55;67m\u{2840}\u{1b}[0m", &t);
        let seg = out.strip_prefix("\u{1b}[38;2;").expect("prefix kept");
        let nums = &seg[..seg.find('m').expect("has m")];
        let p: Vec<u8> = nums.split(';').map(|x| x.parse().unwrap()).collect();
        assert_eq!(p.len(), 3);
        assert!(p[1] > p[0] && p[1] > p[2], "not green-dominant: {nums}");
        // the glyph and the reset ride through untouched
        assert!(out.contains("m\u{2840}\u{1b}[0m"), "{out:?}");
    }

    #[test]
    fn patch_theme_conf_replaces_known_keys_and_preserves_rest() {
        let input = "# Path to the background image\n\
            background=Assets/background.png\n\
            \n\
            # Font Family\n\
            fontFamily=\"Fira Sans\"\n\
            \n\
            mPrimary=#76946a\n\
            mOnPrimary=#e6e1e5\n\
            mUnknown=#deadbe\n";
        let colors = json!({
            "mPrimary": "#71b3ca",
            "mOnPrimary": "#181307",
        });
        let out = patch_theme_conf(input, &colors);
        assert!(out.contains("mPrimary=#71b3ca"));
        assert!(out.contains("mOnPrimary=#181307"));
        assert!(out.contains("background=Assets/background.png"));
        assert!(out.contains("# Path to the background image"));
        assert!(out.contains("fontFamily=\"Fira Sans\""));
        assert!(out.contains("mUnknown=#deadbe"));
        assert!(out.ends_with('\n'));
        assert!(!out.contains("#76946a"));
    }

    #[test]
    fn patch_theme_conf_preserves_input_when_no_keys_match() {
        let input = "background=Assets/background.png\n# nothing to do\n";
        let colors = json!({ "mPrimary": "#000000" });
        let out = patch_theme_conf(input, &colors);
        assert_eq!(out, input);
    }

    #[test]
    fn patch_theme_conf_passes_through_when_colors_not_object() {
        let input = "mPrimary=#76946a\n";
        let colors = json!("not an object");
        let out = patch_theme_conf(input, &colors);
        assert_eq!(out, input);
    }

    #[test]
    fn patch_theme_conf_handles_no_trailing_newline() {
        let input = "mPrimary=#76946a";
        let colors = json!({ "mPrimary": "#71b3ca" });
        let out = patch_theme_conf(input, &colors);
        assert_eq!(out, "mPrimary=#71b3ca");
    }

    #[test]
    fn noctalia_palette_gives_both_modes_the_theme_in_v5_shape() {
        let t = find_predefined("tokyo-night").unwrap();
        let p = noctalia_palette(&t);
        assert_eq!(p["dark"], p["light"]);
        assert_eq!(p["dark"]["mPrimary"], json!(t.blue));
        assert_eq!(p["dark"]["mSurface"], json!(t.bg));
        assert_eq!(p["dark"]["terminal"]["normal"]["black"], json!(t.black));
        assert_eq!(p["dark"]["terminal"]["bright"]["white"], json!(t.light_fg));
    }

    #[test]
    fn the_palette_goes_where_v5_reads_it() {
        // The only test that touches NOCTALIA_CONFIG_DIR.
        std::env::set_var("NOCTALIA_CONFIG_DIR", "/cfg/noctalia");
        let got = noctalia_palette_path().unwrap();
        std::env::remove_var("NOCTALIA_CONFIG_DIR");
        assert_eq!(got, PathBuf::from("/cfg/noctalia/palettes/Grogu.json"));
    }

    #[test]
    fn writing_the_palette_creates_the_palettes_dir() {
        let dir = std::env::temp_dir().join(format!("grogu-test-palette-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("palettes/Grogu.json");
        write_noctalia_palette(&path, &find_predefined("dracula").unwrap()).unwrap();
        let back: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(back["dark"].is_object() && back["light"].is_object());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn wallpaper_from_msg_trims_the_line_and_needs_a_real_file() {
        let dir = std::env::temp_dir().join(format!("grogu-test-wp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let wp = dir.join("current.jpg");
        fs::write(&wp, b"x").unwrap();
        assert_eq!(
            wallpaper_from_msg(&format!("{}\n", wp.display())),
            Some(wp.clone())
        );
        assert_eq!(
            wallpaper_from_msg(&format!("{}\n", dir.join("gone.png").display())),
            None
        );
        assert_eq!(wallpaper_from_msg(""), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn terminal_targets_emit_distinct_brights() {
        // Tokyo Night has canonical bright accents distinct from the
        // normal ones — they must reach every terminal emitter.
        let t = find_predefined("tokyo-night").unwrap();
        assert_ne!(t.red, t.bright_red);
        let kitty = kitty_conf(&t);
        assert!(kitty.contains("color1  #f7768e"));
        assert!(kitty.contains("color9  #ff899d"));
        let ghostty = ghostty_conf(&t);
        assert!(ghostty.contains("palette = 9=#ff899d"));
        let vim = vim_colorscheme(&t);
        assert!(vim.contains("let g:terminal_color_9  = \"#ff899d\""));
        let noctalia = noctalia_scheme_variant(&t);
        assert_eq!(noctalia["terminal"]["bright"]["red"], "#ff899d");
        assert_eq!(noctalia["terminal"]["normal"]["red"], "#f7768e");
    }

    #[test]
    fn orange_and_magenta_are_distinct_accents_that_reach_vim() {
        for slug in ["tokyo-night", "catppuccin", "dracula", "thanatos"] {
            let t = find_predefined(slug).unwrap();
            assert!(!t.orange.is_empty() && !t.magenta.is_empty(), "{slug}");
            // Distinct from the neighbours they sit between on the hue wheel,
            // or they would be pointless extra roles.
            assert_ne!(t.orange, t.yellow, "{slug} orange vs yellow");
            assert_ne!(t.orange, t.red, "{slug} orange vs red");
            assert_ne!(t.magenta, t.purple, "{slug} magenta vs purple");
            // The vim colorscheme is the consumer — both must appear in it.
            let vim = vim_colorscheme(&t);
            assert!(
                vim.contains(&format!("guifg={}", t.orange)),
                "{slug} orange in vim"
            );
            assert!(
                vim.contains(&format!("guifg={}", t.magenta)),
                "{slug} magenta in vim"
            );
        }
    }

    #[test]
    fn accent_drives_noctalia_primary_and_thanatos_is_crimson() {
        // Predefined and extracted palettes keep accent == blue, so the UI
        // primary is unchanged for them.
        for slug in ["tokyo-night", "catppuccin", "dracula"] {
            let t = find_predefined(slug).unwrap();
            assert_eq!(t.accent, t.blue, "{slug} accent must stay the blue");
        }
        // thanatos pins the chrome to the fixed crimson while keeping a readable
        // ANSI blue (so terminals are not monochrome).
        let th = find_predefined("thanatos").unwrap();
        assert_eq!(th.accent, "#b01624");
        assert_ne!(th.accent, th.blue, "thanatos keeps a distinct ANSI blue");
        // mPrimary (Noctalia's primary) must read the accent, not the blue.
        let noctalia = noctalia_scheme_variant(&th);
        assert_eq!(noctalia["mPrimary"], "#b01624");
        assert_eq!(noctalia["terminal"]["normal"]["blue"], th.blue);
    }

    #[test]
    fn color_mode_pins_an_arbitrary_accent_on_the_readable_base() {
        // Accepts with or without '#', any case; rejects the rest.
        assert_eq!(parse_hex_color("#B01624").unwrap(), "#b01624");
        assert_eq!(parse_hex_color("3b82f6").unwrap(), "#3b82f6");
        assert!(parse_hex_color("#xyz").is_err());
        assert!(parse_hex_color("fff").is_err());
        assert!(parse_hex_color("#b01624ff").is_err());

        let t = theme_from_color("3b82f6").unwrap();
        // The seed drives the UI accent and the keyboard...
        assert_eq!(t.accent, "#3b82f6");
        assert_eq!(t.dominant, "#3b82f6");
        assert_eq!(noctalia_scheme_variant(&t)["mPrimary"], "#3b82f6");
        // ...while the ANSI palette stays the readable thanatos base, so
        // terminals are not recoloured by the seed.
        let base = find_predefined("thanatos").unwrap();
        assert_eq!(t.red, base.red);
        assert_eq!(t.green, base.green);
        assert_eq!(t.blue, base.blue);
        assert_eq!(
            noctalia_scheme_variant(&t)["terminal"]["normal"]["blue"],
            base.blue
        );
        // extracted ⇒ teleia gets the full palette, not a bogus theme name.
        assert!(t.extracted);
    }

    #[test]
    fn greeter_skip_respects_a_locked_login_screen() {
        use std::io::{Error, ErrorKind};
        let p = Path::new("/usr/share/sddm/themes/noctalia/theme.conf");
        // A read-only (locked/pinned) login screen: calm skip, and crucially no
        // chmod/sudo nag that would fire every wallpaper change and undo the lock.
        let denied = greeter_skip("colors", p, &Error::from(ErrorKind::PermissionDenied));
        assert!(denied.contains("read-only"), "{denied}");
        assert!(
            !denied.contains("chmod") && !denied.contains("sudo") && !denied.contains("666"),
            "a locked greeter must not be nagged with a fix: {denied}"
        );
        // Any other error is genuinely unexpected and surfaced.
        let other = greeter_skip("bg", p, &Error::from(ErrorKind::Other));
        assert!(other.contains("can't write"), "{other}");
    }

    #[test]
    fn vim_colorscheme_covers_modern_nvim_groups() {
        // Modern neovim highlights through Treesitter captures and LSP
        // semantic tokens, with diagnostics and plugin groups on top — all of
        // which a classic-vim-only colorscheme would leave unthemed.
        let t = find_predefined("tokyo-night").unwrap();
        let vim = vim_colorscheme(&t);
        assert!(vim.contains("hi @variable "), "treesitter @variable");
        assert!(vim.contains("hi @function.builtin"), "treesitter builtin");
        assert!(vim.contains("hi @keyword.return"), "treesitter keyword");
        assert!(
            vim.contains("hi link @lsp.type.function   @function"),
            "lsp semantic token link"
        );
        assert!(
            vim.contains("hi DiagnosticUnderlineError"),
            "expanded diagnostics"
        );
        assert!(vim.contains("hi GitSignsAdd"), "plugin group (gitsigns)");
    }

    #[test]
    fn teleia_palette_json_ships_the_full_extended_palette() {
        let t = find_predefined("tokyo-night").unwrap();
        let v: serde_json::Value = serde_json::from_str(&teleia_palette_json(&t)).unwrap();
        // The ten core keys teleia requires, plus the ten extended ones it reads
        // when present — grogu must ship all twenty so teleia's palette is full.
        for key in [
            "bg",
            "bg_hl",
            "fg",
            "dim",
            "red",
            "green",
            "yellow",
            "blue",
            "purple",
            "cyan",
            "orange",
            "magenta",
            "light_fg",
            "black",
            "bright_red",
            "bright_green",
            "bright_yellow",
            "bright_blue",
            "bright_purple",
            "bright_cyan",
        ] {
            assert!(
                v.get(key).and_then(|x| x.as_str()).is_some(),
                "teleia_palette_json missing key {key}"
            );
        }
        // The extended values carry the theme's own colours, not a default.
        assert_eq!(v["orange"], t.orange);
        assert_eq!(v["magenta"], t.magenta);
        assert_eq!(v["black"], t.black);
        assert_eq!(v["bright_blue"], t.bright_blue);
    }

    #[test]
    fn brighten_raises_lightness_keeps_hue() {
        let c = Lab::new(60.0, 20.0, -30.0);
        let b = brighten(c);
        assert!(b.l > c.l);
        assert_eq!((b.a, b.b), (c.a, c.b));
        // Already-bright accents saturate at the cap instead of clipping
        // out of gamut.
        assert_eq!(brighten(Lab::new(80.0, 0.0, 0.0)).l, 87.0);
    }

    #[test]
    fn pick_accent_is_never_muddy_and_tracks_the_target_hue() {
        // A pool of only near-grey clusters: the muddy-wallpaper case.
        let muddy = [
            Lab::new(50.0, 2.0, -1.0),
            Lab::new(40.0, -1.0, 2.0),
            Lab::new(60.0, 0.0, 0.0),
        ];
        for hue in [25.0_f32, 45.0, 130.0, 230.0, 330.0] {
            let c = pick_accent(&muddy, hue);
            let chroma = (c.a * c.a + c.b * c.b).sqrt();
            assert!(
                chroma >= MIN_ACCENT_CHROMA - 0.5,
                "hue {hue}: chroma {chroma} is muddy"
            );
            assert!(
                hue_distance(lab_hue_deg(c), hue) < 25.0,
                "hue {hue}: off target"
            );
        }
        // A vivid cluster at the target hue passes through: still >= floor,
        // hue preserved, not dragged off.
        let vivid = [Lab::new(60.0, 40.0, 40.0)]; // hue ~45 deg, chroma ~57
        let c = pick_accent(&vivid, 45.0);
        assert!((c.a * c.a + c.b * c.b).sqrt() >= MIN_ACCENT_CHROMA);
        assert!(hue_distance(lab_hue_deg(c), 45.0) < 20.0);
    }

    #[test]
    fn patch_theme_conf_no_prefix_collision_between_msurface_and_msurfacevariant() {
        let input = "mSurface=#000000\nmSurfaceVariant=#111111\n";
        let colors = json!({
            "mSurface": "#aaaaaa",
            "mSurfaceVariant": "#bbbbbb",
        });
        let out = patch_theme_conf(input, &colors);
        assert!(out.contains("mSurface=#aaaaaa\n"));
        assert!(out.contains("mSurfaceVariant=#bbbbbb\n"));
    }

    #[test]
    fn kbd_sets_static_on_the_keyboard_and_both_lightbar_zones() {
        let t = find_predefined("tokyo-night").unwrap();
        // dry_run never shells out to asusctl — it returns the command strings.
        let msg = apply_kbd(&t, true).unwrap();
        assert!(msg.contains("effect static"), "{msg}");
        // The LED takes the UI accent, so it matches the Noctalia bar. Tokyo
        // Night's accent is its blue (#7aa2f7).
        assert_eq!(t.accent, "#7aa2f7");
        assert!(msg.contains("-c 7aa2f7"), "{msg}");
        // Keyboard (default zone) plus both lightbar zones are each driven.
        assert!(msg.contains("kbd keyboard:"), "{msg}");
        assert!(msg.contains("--zone lightbar-left"), "{msg}");
        assert!(msg.contains("--zone lightbar-right"), "{msg}");
        // And the Flow Z13's lightbar, which only z13ctl reaches.
        assert!(
            msg.contains("z13ctl --device lightbar apply --mode static --color 7aa2f7"),
            "{msg}"
        );
    }

    #[test]
    fn kbd_uses_the_wallpaper_main_colour_else_the_accent() {
        // Predefined theme: no wallpaper (dominant empty) → use the UI accent.
        let t = find_predefined("tokyo-night").unwrap();
        let accent = t.accent.trim_start_matches('#').to_string();
        assert!(
            apply_kbd(&t, true)
                .unwrap()
                .contains(&format!("-c {accent}")),
            "predefined should use the accent"
        );
        // Extracted theme: carries the wallpaper's main colour by area → use it.
        let mut e = find_predefined("tokyo-night").unwrap();
        e.dominant = "#2fbf4f".into();
        let msg = apply_kbd(&e, true).unwrap();
        assert!(msg.contains("-c 2fbf4f"), "{msg}");
        assert!(!msg.contains(&format!("-c {accent}")), "{msg}");
    }

    #[test]
    fn main_colour_by_area_scores_area_times_chroma() {
        let grey = Lab::new(12.0, 1.0, -1.0); // below the chroma floor
        let green = Lab::new(60.0, -45.0, 40.0);
        let blue = Lab::new(50.0, 10.0, -50.0);
        // A big near-neutral background + a smaller vivid green: the green wins
        // because the grey is below the chroma floor, even though it covers more.
        let got = main_colour_by_area(&[(0.8, grey), (0.2, green)]);
        assert_eq!((got.a, got.b), (green.a, green.b), "should pick the green");
        // Two colourful clusters of similar chroma: the larger area wins.
        let got = main_colour_by_area(&[(0.3, green), (0.7, blue)]);
        assert_eq!(
            (got.a, got.b),
            (blue.a, blue.b),
            "larger coloured area wins"
        );
    }

    #[test]
    fn main_colour_by_area_skips_near_white_text() {
        // The amdgruv case: a large near-white cream (light text, L≈87) has a
        // higher area×chroma than a small coloured logo, but the L cap excludes
        // it so the logo — the colour that distinguishes the wallpaper — wins.
        // Raw area×chroma favours the cream (0.6%·22 ≈ 13 > 0.2%·28 ≈ 6), so
        // only the L cap makes the logo win.
        let cream = Lab::new(87.5, 2.0, 22.0); // chroma ~22, area 0.6%
        let logo = Lab::new(50.0, -20.0, 20.0); // chroma ~28, area 0.2%
        let got = main_colour_by_area(&[(0.006, cream), (0.002, logo)]);
        assert_eq!((got.a, got.b), (logo.a, logo.b), "near-white text excluded");
    }

    #[test]
    fn main_colour_by_area_falls_back_when_colourless() {
        // No cluster clears the chroma floor → fall back to the most saturated.
        let grey = Lab::new(12.0, 1.0, -1.0);
        let near_grey = Lab::new(40.0, 3.0, 2.0);
        let got = main_colour_by_area(&[(0.9, grey), (0.1, near_grey)]);
        assert_eq!(
            (got.a, got.b),
            (near_grey.a, near_grey.b),
            "fallback = most saturated"
        );
    }

    #[test]
    fn btop_theme_carries_the_palette() {
        let t = find_predefined("thanatos").unwrap();
        let th = btop_theme(&t);
        assert!(th.contains(&format!("theme[main_bg]=\"{}\"", t.bg)), "{th}");
        assert!(th.contains(&format!("theme[main_fg]=\"{}\"", t.fg)), "{th}");
        assert!(
            th.contains(&format!("theme[hi_fg]=\"{}\"", t.accent)),
            "{th}"
        );
        assert!(
            th.contains(&format!("theme[temp_end]=\"{}\"", t.red)),
            "{th}"
        );
        assert!(TARGETS.contains(&"btop"));
    }
}
