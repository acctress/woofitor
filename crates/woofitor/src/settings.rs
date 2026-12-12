use gpui::{Global, Pixels, px};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::theme::{ParsedTheme, Theme, parse_theme};

const DEFAULT_CONFIG: &str = include_str!("../assets/config.toml");
const DEFAULT_THEME: &str = "woofitor-dark";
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
pub struct FontSettings {
    pub family: String,
    size: f32,
    line_height: f32,
}

impl FontSettings {
    pub fn size(&self) -> Pixels {
        px(self.size)
    }

    pub fn line_height(&self) -> Pixels {
        px(self.line_height)
    }
}

#[derive(Clone, Deserialize)]
pub struct EditorSettings {
    #[serde(default = "enabled")]
    pub line_numbers: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            line_numbers: enabled(),
        }
    }
}

fn enabled() -> bool {
    true
}

#[derive(Deserialize)]
struct ConfigFile {
    theme: String,
    font: FontSettings,
    #[serde(default)]
    editor: EditorSettings,
}

#[derive(Clone)]
pub struct Settings {
    pub font: FontSettings,
    pub editor: EditorSettings,
    pub theme: Theme,
    pub theme_name: String,
}

impl Global for Settings {}

impl Settings {
    pub fn load() -> Self {
        let dir = config_dir();
        let config: ConfigFile =
            load_toml(dir.as_ref().map(|d| d.join("config.toml")), DEFAULT_CONFIG);
        let theme = load_theme(&config.theme, dir.as_deref());
        Self {
            font: config.font,
            editor: config.editor,
            theme: theme.theme,
            theme_name: theme.name,
        }
    }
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

fn builtin_theme(name: &str) -> Option<ThemeEntry> {
    BUILTIN_THEMES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(n, source)| {
            ThemeEntry::new(n, parse_theme(source).expect("built-in theme is valid"))
        })
}

fn read_theme(path: &Path) -> Result<ParsedTheme, String> {
    std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|source| parse_theme(&source))
}

pub fn load_theme(name: &str, dir: Option<&Path>) -> ThemeEntry {
    if let Some(path) = dir.map(|d| theme_path(d, name)).filter(|p| p.exists()) {
        match read_theme(&path) {
            Ok(parsed) => return ThemeEntry::new(name, parsed),
            Err(err) => eprintln!("woofitor: ignoring {}: {err}", path.display()),
        }
    }
    builtin_theme(name).unwrap_or_else(|| {
        eprintln!("woofitor: theme {name:?} not found, using {DEFAULT_THEME:?}");
        builtin_theme(DEFAULT_THEME).expect("default theme is built in")
    })
}

pub fn available_themes(dir: Option<&Path>) -> Vec<ThemeEntry> {
    let mut themes: BTreeMap<String, ThemeEntry> = BUILTIN_THEMES
        .iter()
        .filter_map(|(name, _)| builtin_theme(name))
        .map(|entry| (entry.name.clone(), entry))
        .collect();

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
        match read_theme(&path) {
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

        let path = dir.join("config.toml");
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => DEFAULT_CONFIG.to_string(),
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

fn load_toml<T: DeserializeOwned>(path: Option<PathBuf>, fallback: &str) -> T {
    if let Some(path) = path.filter(|p| p.exists()) {
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| toml::from_str(&s).map_err(|e| e.to_string()))
        {
            Ok(value) => return value,
            Err(err) => eprintln!("woofitor: ignoring {}: {err}", path.display()),
        }
    }
    toml::from_str(fallback).expect("built-in config is valid")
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

    #[test]
    fn built_in_files_parse() {
        let config: ConfigFile = toml::from_str(DEFAULT_CONFIG).unwrap();
        assert_eq!(config.theme, DEFAULT_THEME);
        assert!(config.editor.line_numbers);
        for (name, theme) in BUILTIN_THEMES {
            assert!(
                parse_theme(theme).is_ok(),
                "built-in theme {name} must parse"
            );
        }
    }

    #[test]
    fn config_without_editor_section_keeps_line_numbers_on() {
        let source = "theme = \"base16-nord\"

[font]
family = \"Mono\"
size = 14.0
line_height = 20.0
";
        let config: ConfigFile = toml::from_str(source).unwrap();
        assert!(config.editor.line_numbers);
        assert_eq!(config.theme, "base16-nord");
    }

    #[test]
    fn empty_editor_section_keeps_line_numbers_on() {
        let source = "theme = \"x\"

[editor]

[font]
family = \"Mono\"
size = 14.0
line_height = 20.0
";
        let config: ConfigFile = toml::from_str(source).unwrap();
        assert!(config.editor.line_numbers);
    }

    #[test]
    fn unknown_theme_falls_back_to_default() {
        let theme = load_theme("does-not-exist", None);
        assert_eq!(theme.name, DEFAULT_THEME);
    }

    #[test]
    fn lists_every_built_in_theme_once() {
        let names: Vec<String> = available_themes(None).into_iter().map(|t| t.name).collect();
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
        let config: ConfigFile = toml::from_str(&updated).unwrap();
        assert_eq!(config.theme, "base16-nord");
        assert_eq!(
            config.font.family,
            toml::from_str::<ConfigFile>(DEFAULT_CONFIG)
                .unwrap()
                .font
                .family
        );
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
        let config: ConfigFile = toml::from_str(&updated).unwrap();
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
line_height = 20.0
";
        let updated = apply_change(source, &ConfigChange::LineNumbers(false)).unwrap();
        assert!(
            updated.contains(
                "[editor]
line_numbers = false"
            ),
            "{updated}"
        );
        let config: ConfigFile = toml::from_str(&updated).unwrap();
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
