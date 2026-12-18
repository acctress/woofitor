use gpui::{Global, Pixels, px};
use serde::de::Error;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::icons::Icons;
use crate::theme::{ParsedTheme, Theme, parse_theme};

const DEFAULT_CONFIG: &str = include_str!("../assets/config.toml");
pub const CONFIG_FILE: &str = "config.toml";
const BUILTIN_THEMES: &[(&str, &str)] = &[
    (
        "woofitor-dark",
        include_str!("../assets/themes/woofitor-dark.toml"),
    ),
    (
        "base16-catppuccin-latte",
        include_str!("../assets/themes/base16/catppuccin-latte.toml"),
    ),
    (
        "base16-catppuccin-mocha",
        include_str!("../assets/themes/base16/catppuccin-mocha.toml"),
    ),
    (
        "base16-default-dark",
        include_str!("../assets/themes/base16/default-dark.toml"),
    ),
    (
        "base16-eighties",
        include_str!("../assets/themes/base16/eighties.toml"),
    ),
    (
        "base16-gruvbox-dark-hard",
        include_str!("../assets/themes/base16/gruvbox-dark-hard.toml"),
    ),
    (
        "base16-gruvbox-light-hard",
        include_str!("../assets/themes/base16/gruvbox-light-hard.toml"),
    ),
    (
        "base16-material",
        include_str!("../assets/themes/base16/material.toml"),
    ),
    (
        "base16-mocha",
        include_str!("../assets/themes/base16/mocha.toml"),
    ),
    (
        "base16-monokai",
        include_str!("../assets/themes/base16/monokai.toml"),
    ),
    (
        "base16-nord",
        include_str!("../assets/themes/base16/nord.toml"),
    ),
    (
        "base16-ocean",
        include_str!("../assets/themes/base16/ocean.toml"),
    ),
    (
        "base16-onedark",
        include_str!("../assets/themes/base16/onedark.toml"),
    ),
    (
        "base16-solarized-dark",
        include_str!("../assets/themes/base16/solarized-dark.toml"),
    ),
    (
        "base16-solarized-light",
        include_str!("../assets/themes/base16/solarized-light.toml"),
    ),
    (
        "base16-tomorrow",
        include_str!("../assets/themes/base16/tomorrow.toml"),
    ),
    (
        "base16-tomorrow-night",
        include_str!("../assets/themes/base16/tomorrow-night.toml"),
    ),
];

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontSettings {
    pub family: String,
    #[serde(deserialize_with = "positive_pixels")]
    pub size: Pixels,
}

const LINE_HEIGHT_RATIO: f32 = 1.43;

impl FontSettings {
    pub fn line_height(&self) -> Pixels {
        (self.size * LINE_HEIGHT_RATIO).round()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Top,
    Bottom,
    Hidden,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusItem {
    Jobs,
    FileName,
    LineEnding,
    Position,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutSettings {
    pub panels: Side,
    pub tab_bar: Edge,
    pub status_bar: Edge,
    pub find_bar: Side,
    pub status_items: StatusItems,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, try_from = "StatusItemsFile")]
pub struct StatusItems {
    pub left: Vec<StatusItem>,
    pub right: Vec<StatusItem>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusItemsFile {
    left: Vec<StatusItem>,
    right: Vec<StatusItem>,
}

impl TryFrom<StatusItemsFile> for StatusItems {
    type Error = String;

    fn try_from(file: StatusItemsFile) -> Result<Self, String> {
        let all: Vec<StatusItem> = file.left.iter().chain(&file.right).copied().collect();
        if let Some(repeated) = all
            .iter()
            .enumerate()
            .find_map(|(i, item)| all[..i].contains(item).then_some(item))
        {
            return Err(format!("status item {repeated:?} is listed more than once"));
        }
        Ok(Self {
            left: file.left,
            right: file.right,
        })
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorSettings {
    pub line_numbers: bool,
    pub highlight_current_line: bool,
    #[serde(deserialize_with = "pixels")]
    pub gutter_padding: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub gutter_gap: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub cursor_width: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub selection_radius: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub selection_newline_width: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub match_radius: Pixels,
    pub squiggle: SquiggleSettings,
    pub hover: HoverSettings,
    pub completion: CompletionSettings,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoverSettings {
    pub enabled: bool,
    #[serde(rename = "delay_ms", deserialize_with = "millis")]
    pub delay: Duration,
    #[serde(rename = "hide_delay_ms", deserialize_with = "millis")]
    pub hide_delay: Duration,
    #[serde(deserialize_with = "positive_pixels")]
    pub min_width: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub max_width: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub max_height: Pixels,
    #[serde(deserialize_with = "fraction")]
    pub height_fraction: f32,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompletionSettings {
    pub enabled: bool,
    #[serde(deserialize_with = "positive_count")]
    pub max_rows: usize,
    #[serde(deserialize_with = "positive_pixels")]
    pub width: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub docs_width: Pixels,
    #[serde(deserialize_with = "fraction")]
    pub window_fraction: f32,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquiggleSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub thickness: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub amplitude: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub wavelength: Pixels,
    pub glow: bool,
    #[serde(deserialize_with = "pixels")]
    pub glow_radius: Pixels,
    #[serde(deserialize_with = "fraction")]
    pub glow_opacity: f32,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub width: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub height: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiSettings {
    #[serde(deserialize_with = "pixels")]
    pub spacing: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub radius: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub radius_small: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub text_small: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub text_normal: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub text_large: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub icon_button_size: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub icon_button_size_small: Pixels,
    pub tab_bar: TabBarSettings,
    pub status_bar: StatusBarSettings,
    pub panel: PanelSettings,
    pub picker: PickerSettings,
    pub find_bar: FindBarSettings,
    pub go_to_line: GoToLineSettings,
    pub modal: ModalSettings,
    pub jobs_menu: JobsMenuSettings,
    pub empty_state: EmptyStateSettings,
}

impl UiSettings {
    pub fn space(&self, units: f32) -> Pixels {
        self.spacing * units
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabBarSettings {
    #[serde(deserialize_with = "pixels")]
    pub padding: Pixels,
    pub icons: bool,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusBarSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub height: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub width: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickerSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub max_width: Pixels,
    #[serde(deserialize_with = "positive_count")]
    pub max_rows: usize,
    #[serde(deserialize_with = "fraction")]
    pub window_fraction: f32,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindBarSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub width: Pixels,
    #[serde(deserialize_with = "pixels")]
    pub count_width: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoToLineSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub width: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModalSettings {
    #[serde(deserialize_with = "pixels")]
    pub top_offset: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobsMenuSettings {
    #[serde(deserialize_with = "positive_pixels")]
    pub width: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub max_height: Pixels,
    #[serde(deserialize_with = "positive_pixels")]
    pub progress_height: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmptyStateSettings {
    pub visible: bool,
    pub icon: String,
    #[serde(deserialize_with = "positive_pixels")]
    pub icon_size: Pixels,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationSettings {
    #[serde(rename = "modal_ms", deserialize_with = "millis")]
    pub modal: Duration,
    #[serde(rename = "find_bar_ms", deserialize_with = "millis")]
    pub find_bar: Duration,
    #[serde(rename = "panel_ms", deserialize_with = "millis")]
    pub panel: Duration,
    #[serde(rename = "tooltip_ms", deserialize_with = "millis")]
    pub tooltip: Duration,
    #[serde(rename = "selection_fade_ms", deserialize_with = "millis")]
    pub selection_fade: Duration,
    #[serde(rename = "cursor_slide_ms", deserialize_with = "millis")]
    pub cursor_slide: Duration,
    #[serde(rename = "cursor_blink_ms", deserialize_with = "millis")]
    pub cursor_blink: Duration,
    #[serde(rename = "saber_trail_ms", deserialize_with = "millis")]
    pub saber_trail: Duration,
    #[serde(rename = "progress_ms", deserialize_with = "millis")]
    pub progress: Duration,
    #[serde(rename = "squiggle_fade_ms", deserialize_with = "millis")]
    pub squiggle_fade: Duration,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    theme: String,
    font: FontSettings,
    editor: EditorSettings,
    window: WindowSettings,
    layout: LayoutSettings,
    ui: UiSettings,
    animation: AnimationSettings,
    colors: toml::Table,
}

#[derive(Clone)]
pub struct Settings {
    pub font: FontSettings,
    pub editor: EditorSettings,
    pub window: WindowSettings,
    pub layout: LayoutSettings,
    pub ui: UiSettings,
    pub animation: AnimationSettings,
    pub colors: toml::Table,
    pub theme: Theme,
    pub theme_name: String,
    pub icons: Icons,
}

impl Global for Settings {}

impl Settings {
    pub fn read(dir: Option<&Path>) -> Result<Self, String> {
        let config = read_config(dir)?;
        let theme = load_theme(&config.theme, dir, &config.colors)?;
        Ok(Self {
            font: config.font,
            editor: config.editor,
            window: config.window,
            layout: config.layout,
            ui: config.ui,
            animation: config.animation,
            colors: config.colors,
            theme: theme.theme,
            theme_name: theme.name,
            icons: Icons::read(dir)?,
        })
    }

    pub fn built_in() -> Self {
        Self::read(None).expect("built-in config is valid")
    }
}

fn read_config(dir: Option<&Path>) -> Result<ConfigFile, String> {
    let Some(path) = dir.map(|d| d.join(CONFIG_FILE)) else {
        return parse_config(None);
    };
    match std::fs::read_to_string(&path) {
        Ok(source) => parse_config(Some((&path.display().to_string(), &source))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => parse_config(None),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

fn parse_config(user: Option<(&str, &str)>) -> Result<ConfigFile, String> {
    let mut table: toml::Table = toml::from_str(DEFAULT_CONFIG).expect("built-in config is valid");
    let origin = match user {
        Some((origin, source)) => {
            let overlay: toml::Table =
                toml::from_str(source).map_err(|e| format!("{origin}: {e}"))?;
            merge(&mut table, overlay);
            origin
        }
        None => "built-in config",
    };
    table
        .try_into()
        .map_err(|e: toml::de::Error| format!("{origin}: {e}"))
}

pub fn merge(base: &mut toml::Table, overlay: toml::Table) {
    for (key, value) in overlay {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                merge(existing, incoming)
            }
            (Some(slot), value) => *slot = value,
            (None, value) => {
                base.insert(key, value);
            }
        }
    }
}

fn pixels<'de, D: Deserializer<'de>>(d: D) -> Result<Pixels, D::Error> {
    let value = f32::deserialize(d)?;
    if value.is_finite() && value >= 0. {
        Ok(px(value))
    } else {
        Err(D::Error::custom(format!(
            "expected a size of 0 or more, got {value}"
        )))
    }
}

fn positive_pixels<'de, D: Deserializer<'de>>(d: D) -> Result<Pixels, D::Error> {
    let value = f32::deserialize(d)?;
    if value.is_finite() && value > 0. {
        Ok(px(value))
    } else {
        Err(D::Error::custom(format!(
            "expected a size above 0, got {value}"
        )))
    }
}

fn positive_count<'de, D: Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    match usize::deserialize(d)? {
        0 => Err(D::Error::custom("expected a count above 0")),
        count => Ok(count),
    }
}

fn fraction<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let value = f32::deserialize(d)?;
    if value > 0. && value <= 1. {
        Ok(value)
    } else {
        Err(D::Error::custom(format!(
            "expected a fraction above 0 and at most 1, got {value}"
        )))
    }
}

fn millis<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
    u64::deserialize(d).map(Duration::from_millis)
}

#[derive(Clone)]
pub struct ThemeEntry {
    pub name: String,
    pub variant: Option<String>,
    pub theme: Theme,
}

impl ThemeEntry {
    fn new(name: &str, parsed: ParsedTheme) -> Self {
        Self {
            name: name.to_string(),
            variant: parsed.variant,
            theme: parsed.theme,
        }
    }
}

pub fn load_theme(
    name: &str,
    dir: Option<&Path>,
    colors: &toml::Table,
) -> Result<ThemeEntry, String> {
    if let Some(path) = dir.map(|d| theme_path(d, name)) {
        match std::fs::read_to_string(&path) {
            Ok(source) => {
                return parse_theme(&source, colors)
                    .map(|parsed| ThemeEntry::new(name, parsed))
                    .map_err(|e| format!("{}: {e}", path.display()));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{}: {err}", path.display())),
        }
    }
    let (_, source) = BUILTIN_THEMES
        .iter()
        .find(|(builtin, _)| *builtin == name)
        .ok_or_else(|| format!("theme {name:?} not found"))?;
    parse_theme(source, colors)
        .map(|parsed| ThemeEntry::new(name, parsed))
        .map_err(|e| format!("theme {name:?}: {e}"))
}

pub fn available_themes(dir: Option<&Path>, colors: &toml::Table) -> Vec<ThemeEntry> {
    let mut themes: BTreeMap<String, ThemeEntry> = BTreeMap::new();
    for (name, source) in BUILTIN_THEMES {
        match parse_theme(source, colors) {
            Ok(parsed) => {
                themes.insert(name.to_string(), ThemeEntry::new(name, parsed));
            }
            Err(err) => eprintln!("woofitor: skipping theme {name:?}: {err}"),
        }
    }

    let user_files = dir
        .map(|d| d.join("themes"))
        .and_then(|d| std::fs::read_dir(d).ok());
    for file in user_files.into_iter().flatten().flatten() {
        let path = file.path();
        if path.extension().is_none_or(|ext| ext != "toml") {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|source| parse_theme(&source, colors))
        {
            Ok(parsed) => {
                themes.insert(name.to_string(), ThemeEntry::new(name, parsed));
            }
            Err(err) => eprintln!("woofitor: ignoring {}: {err}", path.display()),
        }
    }
    themes.into_values().collect()
}

static CONFIG_WRITES: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());
static NEXT_CONFIG_WRITE: AtomicU64 = AtomicU64::new(1);

pub enum ConfigChange {
    Theme(String),
    LineNumbers(bool),
}

impl ConfigChange {
    fn key(&self) -> &'static str {
        match self {
            Self::Theme(_) => "theme",
            Self::LineNumbers(_) => "editor.line_numbers",
        }
    }

    fn apply(&self, document: &mut toml_edit::DocumentMut) -> Result<(), String> {
        match self {
            Self::Theme(name) => {
                document["theme"] = toml_edit::value(name.as_str());
            }
            Self::LineNumbers(on) => {
                document
                    .entry("editor")
                    .or_insert(toml_edit::table())
                    .as_table_like_mut()
                    .ok_or("`editor` must be a table")?
                    .insert("line_numbers", toml_edit::value(*on));
            }
        }
        Ok(())
    }
}

pub struct ConfigWrite {
    sequence: u64,
    change: ConfigChange,
}

impl ConfigWrite {
    pub fn new(change: ConfigChange) -> Self {
        Self {
            sequence: NEXT_CONFIG_WRITE.fetch_add(1, Ordering::Relaxed),
            change,
        }
    }

    pub fn save(self) -> Result<(), String> {
        let dir = config_dir().ok_or("no config directory on this system")?;
        let mut written = CONFIG_WRITES.lock().unwrap_or_else(|e| e.into_inner());
        if !is_newest(&written, &self) {
            return Ok(());
        }

        let path = dir.join(CONFIG_FILE);
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(format!("{}: {err}", path.display())),
        };
        let updated =
            apply_change(&source, &self.change).map_err(|e| format!("{}: {e}", path.display()))?;

        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let temp = dir.join(format!(
            ".config.toml.woofitor-tmp-{}-{}",
            std::process::id(),
            self.sequence
        ));
        let result = std::fs::write(&temp, updated).and_then(|()| std::fs::rename(&temp, &path));
        if let Err(err) = result {
            std::fs::remove_file(&temp).ok();
            return Err(format!("{}: {err}", path.display()));
        }
        written.insert(self.change.key(), self.sequence);
        Ok(())
    }
}

fn is_newest(written: &BTreeMap<&'static str, u64>, write: &ConfigWrite) -> bool {
    written
        .get(write.change.key())
        .is_none_or(|&last| last < write.sequence)
}

fn apply_change(source: &str, change: &ConfigChange) -> Result<String, String> {
    let mut document: toml_edit::DocumentMut = source.parse().map_err(|e| format!("{e}"))?;
    change.apply(&mut document)?;
    Ok(document.to_string())
}

fn theme_path(dir: &Path, name: &str) -> PathBuf {
    dir.join("themes").join(format!("{name}.toml"))
}

pub fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base =
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"));
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));

    base.map(|b| b.join("woofitor"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_THEME: &str = "woofitor-dark";

    fn layered(source: &str) -> Result<ConfigFile, String> {
        parse_config(Some(("test config", source)))
    }

    #[test]
    fn built_in_files_parse() {
        let config = parse_config(None).unwrap();
        assert_eq!(config.theme, DEFAULT_THEME);
        assert!(config.editor.line_numbers);
        assert!(config.colors.is_empty());
        for (name, theme) in BUILTIN_THEMES {
            assert!(
                parse_theme(theme, &toml::Table::new()).is_ok(),
                "built-in theme {name} must parse"
            );
        }
        assert_eq!(Settings::built_in().theme_name, DEFAULT_THEME);
    }

    #[test]
    fn user_config_overrides_only_the_keys_it_sets() {
        let config = layered(
            "theme = \"base16-nord\"
[ui.picker]
max_rows = 5
",
        )
        .unwrap();
        let defaults = parse_config(None).unwrap();
        assert_eq!(config.theme, "base16-nord");
        assert_eq!(config.ui.picker.max_rows, 5);
        assert_eq!(config.ui.picker.max_width, defaults.ui.picker.max_width);
        assert_eq!(config.font.family, defaults.font.family);
        assert!(config.editor.line_numbers);
    }

    #[test]
    fn empty_user_config_is_the_default() {
        let config = layered("").unwrap();
        assert_eq!(config.theme, DEFAULT_THEME);
        assert_eq!(config.animation.modal, Duration::from_millis(160));
    }

    #[test]
    fn rejects_unknown_keys() {
        let err = layered(
            "[font]
line_heigth = 20.0
",
        )
        .err()
        .unwrap();
        assert!(err.contains("line_heigth"), "{err}");
        assert!(err.starts_with("test config"), "{err}");
    }

    #[test]
    fn rejects_invalid_values() {
        for bad in [
            "[font]
size = 0.0",
            "[ui]
radius = -1.0",
            "[ui.picker]
max_rows = 0",
            "[ui.picker]
window_fraction = 1.5",
            "[animation]
modal_ms = -5",
            "[ui]
spacing = \"wide\"",
            "theme = ",
        ] {
            assert!(layered(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn line_height_follows_font_size() {
        let at = |size: f32| {
            layered(&format!(
                "[font]
size = {size:.1}
"
            ))
            .unwrap()
        };
        assert_eq!(at(14.).font.line_height(), gpui::px(20.));
        assert_eq!(at(28.).font.line_height(), gpui::px(40.));
        assert!(
            layered(
                "[font]
line_height = 20.0
"
            )
            .is_err()
        );
    }

    #[test]
    fn layout_is_configurable() {
        let config = layered(
            "[layout]
panels = \"right\"
tab_bar = \"hidden\"
status_bar = \"top\"
             [layout.status_items]
left = [\"position\"]
right = [\"jobs\"]
",
        )
        .unwrap();
        assert_eq!(config.layout.panels, Side::Right);
        assert_eq!(config.layout.tab_bar, Edge::Hidden);
        assert_eq!(config.layout.status_bar, Edge::Top);
        assert_eq!(config.layout.find_bar, Side::Right);
        assert_eq!(config.layout.status_items.left, vec![StatusItem::Position]);
        assert_eq!(config.layout.status_items.right, vec![StatusItem::Jobs]);
    }

    #[test]
    fn rejects_bad_layouts() {
        for bad in [
            "[layout]
panels = \"middle\"",
            "[layout.status_items]
left = [\"jobs\"]
right = [\"jobs\"]",
            "[layout.status_items]
left = [\"clock\"]",
        ] {
            assert!(layered(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn merge_replaces_leaves_and_recurses_into_tables() {
        let mut base: toml::Table = toml::from_str(
            "a = 1
[t]
x = 1
y = 2
",
        )
        .unwrap();
        let overlay: toml::Table = toml::from_str(
            "b = 3
[t]
y = 9
",
        )
        .unwrap();
        merge(&mut base, overlay);
        let expected: toml::Table = toml::from_str(
            "a = 1
b = 3
[t]
x = 1
y = 9
",
        )
        .unwrap();
        assert_eq!(base, expected);
    }

    #[test]
    fn colour_overrides_reach_the_theme() {
        let config = layered(
            "[colors]
cursor = \"#ff0000\"
",
        )
        .unwrap();
        let theme = load_theme(&config.theme, None, &config.colors).unwrap();
        assert_eq!(theme.theme.cursor, gpui::rgb(0xff0000));
    }

    #[test]
    fn unknown_theme_is_an_error() {
        let err = load_theme("does-not-exist", None, &toml::Table::new())
            .err()
            .unwrap();
        assert!(err.contains("does-not-exist"), "{err}");
    }

    #[test]
    fn lists_every_built_in_theme_once() {
        let names: Vec<String> = available_themes(None, &toml::Table::new())
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names.len(), BUILTIN_THEMES.len());
        assert!(names.contains(&"base16-ocean".to_string()));
        assert!(names.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn theme_change_keeps_comments_and_other_settings() {
        let updated =
            apply_change(DEFAULT_CONFIG, &ConfigChange::Theme("base16-nord".into())).unwrap();
        assert!(updated.contains("# woofitor config"));
        assert!(updated.contains("theme = \"base16-nord\""));
        let config = layered(&updated).unwrap();
        assert_eq!(config.theme, "base16-nord");
        assert_eq!(config.font.family, parse_config(None).unwrap().font.family);
    }

    #[test]
    fn change_refuses_invalid_config() {
        assert!(apply_change("theme = ", &ConfigChange::Theme("base16-nord".into())).is_err());
        assert!(apply_change("theme = ", &ConfigChange::LineNumbers(false)).is_err());
    }

    #[test]
    fn line_numbers_change_keeps_comments_and_other_settings() {
        let updated = apply_change(DEFAULT_CONFIG, &ConfigChange::LineNumbers(false)).unwrap();
        assert!(updated.contains("# woofitor config"));
        let config = layered(&updated).unwrap();
        assert!(!config.editor.line_numbers);
        assert_eq!(config.theme, DEFAULT_THEME);
        assert_eq!(updated.matches("[editor]").count(), 1);
    }

    #[test]
    fn line_numbers_change_creates_missing_editor_table() {
        let source = "theme = \"x\"

[font]
family = \"Mono\"
size = 14.0
";
        let updated = apply_change(source, &ConfigChange::LineNumbers(false)).unwrap();
        assert!(
            updated.contains(
                "[editor]
line_numbers = false"
            ),
            "{updated}"
        );
        let config = layered(&updated).unwrap();
        assert!(!config.editor.line_numbers);
        assert_eq!(config.font.family, "Mono");
    }

    #[test]
    fn line_numbers_change_refuses_non_table_editor() {
        let source = "theme = \"x\"
editor = 5
";
        assert!(apply_change(source, &ConfigChange::LineNumbers(false)).is_err());
    }

    #[test]
    fn stale_write_is_skipped_only_for_its_own_key() {
        let theme = ConfigWrite::new(ConfigChange::Theme("a".into()));
        let line_numbers = ConfigWrite::new(ConfigChange::LineNumbers(false));
        let newer_theme = ConfigWrite::new(ConfigChange::Theme("b".into()));

        let mut written = BTreeMap::new();
        written.insert(line_numbers.change.key(), line_numbers.sequence);
        assert!(is_newest(&written, &theme));

        written.insert(newer_theme.change.key(), newer_theme.sequence);
        assert!(!is_newest(&written, &theme));
        assert!(is_newest(
            &written,
            &ConfigWrite::new(ConfigChange::Theme("c".into()))
        ));
    }
}
