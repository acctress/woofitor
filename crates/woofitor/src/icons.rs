use gpui::{App, SharedString};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use crate::settings::merge;

pub const ICONS_FILE: &str = "icons.toml";
pub const ICON_FONT: &str = "Symbols Nerd Font Mono";
const DEFAULT_ICONS: &str = include_str!("../assets/icons.toml");
const FONT: &[u8] = include_bytes!("../assets/fonts/Symbols.ttf");

pub fn register_font(cx: &App) {
    cx.text_system()
        .add_fonts(vec![Cow::Borrowed(FONT)])
        .expect("built-in icon font is valid");
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Icon {
    pub glyph: SharedString,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Icons {
    default: Icon,
    #[serde(default)]
    names: HashMap<String, Icon>,
    #[serde(default)]
    extensions: HashMap<String, Icon>,
}

impl Icons {
    pub fn read(dir: Option<&Path>) -> Result<Self, String> {
        let Some(path) = dir.map(|d| d.join(ICONS_FILE)) else {
            return parse(None);
        };
        match std::fs::read_to_string(&path) {
            Ok(source) => parse(Some((&path.display().to_string(), &source))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => parse(None),
            Err(err) => Err(format!("{}: {err}", path.display())),
        }
    }

    pub fn for_path(&self, path: Option<&Path>) -> &Icon {
        let Some(name) = path.and_then(Path::file_name) else {
            return &self.default;
        };
        let name = name.to_string_lossy().to_lowercase();
        self.names
            .get(&name)
            .or_else(|| {
                name.match_indices('.')
                    .find_map(|(dot, _)| self.extensions.get(&name[dot + 1..]))
            })
            .unwrap_or(&self.default)
    }
}

fn parse(user: Option<(&str, &str)>) -> Result<Icons, String> {
    let mut table: toml::Table = toml::from_str(DEFAULT_ICONS).expect("built-in icons are valid");
    lowercase_keys(&mut table);
    let origin = match user {
        Some((origin, source)) => {
            let mut overlay: toml::Table =
                toml::from_str(source).map_err(|e| format!("{origin}: {e}"))?;
            lowercase_keys(&mut overlay);
            merge(&mut table, overlay);
            origin
        }
        None => "built-in icons",
    };
    let icons: Icons = table
        .try_into()
        .map_err(|e: toml::de::Error| format!("{origin}: {e}"))?;
    let empty = std::iter::once(("default", &icons.default))
        .chain(icons.names.iter().map(|(k, v)| (k.as_str(), v)))
        .chain(icons.extensions.iter().map(|(k, v)| (k.as_str(), v)))
        .find(|(_, icon)| icon.glyph.is_empty());
    if let Some((key, _)) = empty {
        return Err(format!("{origin}: icon {key:?} has an empty glyph"));
    }
    Ok(icons)
}

fn lowercase_keys(table: &mut toml::Table) {
    for section in ["names", "extensions"] {
        if let Some(toml::Value::Table(entries)) = table.remove(section) {
            let lowered = entries
                .into_iter()
                .map(|(key, value)| (key.to_lowercase(), value))
                .collect();
            table.insert(section.into(), toml::Value::Table(lowered));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(icons: &Icons, path: &str) -> SharedString {
        icons.for_path(Some(Path::new(path))).glyph.clone()
    }

    #[test]
    fn built_in_icons_parse() {
        let icons = parse(None).unwrap();
        assert_eq!(glyph(&icons, "main.rs"), "\u{E68B}");
        assert_eq!(icons.for_path(None).glyph, icons.default.glyph);
    }

    #[test]
    fn names_win_over_extensions_and_ignore_case() {
        let icons = parse(None).unwrap();
        assert_eq!(glyph(&icons, "src/Cargo.toml"), "\u{E68B}");
        assert_eq!(glyph(&icons, "other.toml"), "\u{E6B2}");
        assert_eq!(glyph(&icons, "MAKEFILE"), "\u{E779}");
    }

    #[test]
    fn longest_extension_wins() {
        let icons = parse(None).unwrap();
        assert_eq!(
            icons.for_path(Some(Path::new("lib.d.ts"))).color.as_deref(),
            Some("orange")
        );
        assert_eq!(
            icons.for_path(Some(Path::new("lib.ts"))).color.as_deref(),
            Some("blue")
        );
    }

    #[test]
    fn unknown_files_get_the_default() {
        let icons = parse(None).unwrap();
        for path in ["notes", "archive.unknownext", "trailing."] {
            assert_eq!(glyph(&icons, path), icons.default.glyph);
        }
    }

    #[test]
    fn user_file_adds_and_overrides() {
        let icons = parse(Some((
            "test icons",
            "[extensions]\nRS = { glyph = \"R\" }\nFoo = { glyph = \"F\", color = \"red\" }",
        )))
        .unwrap();
        assert_eq!(glyph(&icons, "main.rs"), "R");
        assert_eq!(glyph(&icons, "x.foo"), "F");
        assert_eq!(glyph(&icons, "x.py"), "\u{E606}");
    }

    #[test]
    fn rejects_bad_user_files() {
        for source in [
            "[extensions]\nrs = { glyph = \"\" }",
            "[extensions]\nrs = { glyph = \"R\", colour = \"red\" }",
            "[default]\nglyph = \"\"",
            "[icons]",
        ] {
            assert!(parse(Some(("test icons", source))).is_err(), "{source}");
        }
    }
}
