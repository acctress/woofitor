use gpui::{Rgba, rgb, rgba};
use serde::{Deserialize, Deserializer, de::Error};
use std::collections::BTreeMap;

use woofitor_core::Severity;

use crate::settings::merge;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    #[serde(deserialize_with = "hex")]
    pub text: Rgba,
    #[serde(deserialize_with = "hex")]
    pub text_muted: Rgba,
    #[serde(deserialize_with = "hex")]
    pub editor_bg: Rgba,
    #[serde(deserialize_with = "hex")]
    pub cursor_line_bg: Rgba,
    #[serde(deserialize_with = "hex")]
    pub cursor: Rgba,
    #[serde(default, deserialize_with = "optional_hex")]
    pub cursor_glow: Option<Rgba>,
    #[serde(deserialize_with = "hex")]
    pub selection: Rgba,
    #[serde(deserialize_with = "hex")]
    pub panel_bg: Rgba,
    #[serde(deserialize_with = "hex")]
    pub border: Rgba,
    #[serde(deserialize_with = "hex")]
    pub hover_bg: Rgba,
    #[serde(deserialize_with = "hex")]
    pub find_match: Rgba,
    #[serde(deserialize_with = "hex")]
    pub find_match_active: Rgba,
    #[serde(deserialize_with = "hex")]
    pub error: Rgba,
    #[serde(deserialize_with = "hex")]
    pub warning: Rgba,
    #[serde(deserialize_with = "hex")]
    pub info: Rgba,
    #[serde(deserialize_with = "hex")]
    pub hint: Rgba,
    #[serde(default, deserialize_with = "hex_map")]
    pub syntax: BTreeMap<String, Rgba>,
    #[serde(default, deserialize_with = "hex_map")]
    pub accents: BTreeMap<String, Rgba>,
}

impl Theme {
    pub fn severity(&self, severity: Severity) -> Rgba {
        match severity {
            Severity::Error => self.error,
            Severity::Warning => self.warning,
            Severity::Info => self.info,
            Severity::Hint => self.hint,
        }
    }

    pub fn syntax_color(&self, capture: &str) -> Option<Rgba> {
        let mut name = capture;
        loop {
            if let Some(color) = self.syntax.get(name) {
                return Some(*color);
            }
            name = &name[..name.rfind('.')?];
        }
    }

    pub fn accent(&self, name: Option<&str>) -> Option<Rgba> {
        self.accents.get(name?).copied()
    }
}

#[derive(Deserialize)]
struct Base16 {
    variant: Option<String>,
    palette: Base16Palette,
}

#[derive(Deserialize)]
struct Base16Palette {
    #[serde(deserialize_with = "hex")]
    base00: Rgba,
    #[serde(deserialize_with = "hex")]
    base01: Rgba,
    #[serde(deserialize_with = "hex")]
    base02: Rgba,
    #[serde(deserialize_with = "hex")]
    base03: Rgba,
    #[serde(deserialize_with = "hex")]
    base04: Rgba,
    #[serde(deserialize_with = "hex")]
    base05: Rgba,
    #[serde(deserialize_with = "hex")]
    base08: Rgba,
    #[serde(deserialize_with = "hex")]
    base09: Rgba,
    #[serde(rename = "base0A", alias = "base0a", deserialize_with = "hex")]
    base0a: Rgba,
    #[serde(rename = "base0B", alias = "base0b", deserialize_with = "hex")]
    base0b: Rgba,
    #[serde(rename = "base0C", alias = "base0c", deserialize_with = "hex")]
    base0c: Rgba,
    #[serde(rename = "base0D", alias = "base0d", deserialize_with = "hex")]
    base0d: Rgba,
    #[serde(rename = "base0E", alias = "base0e", deserialize_with = "hex")]
    base0e: Rgba,
    #[serde(rename = "base0F", alias = "base0f", deserialize_with = "hex")]
    base0f: Rgba,
}

fn base16_table(p: &Base16Palette) -> toml::Table {
    let tint = |color: Rgba, alpha: f32| Rgba { a: alpha, ..color };
    let hex_table = |pairs: &[(&str, Rgba)]| -> toml::Table {
        pairs
            .iter()
            .map(|(name, color)| (name.to_string(), toml::Value::String(to_hex(*color))))
            .collect()
    };
    let mut table = hex_table(&[
        ("text", p.base05),
        ("text_muted", p.base04),
        ("editor_bg", p.base00),
        ("cursor_line_bg", p.base01),
        ("cursor", p.base05),
        ("cursor_glow", p.base0d),
        ("selection", p.base02),
        ("panel_bg", p.base01),
        ("border", p.base02),
        ("hover_bg", p.base02),
        ("find_match", tint(p.base0a, 0.25)),
        ("find_match_active", tint(p.base0a, 0.6)),
        ("error", p.base08),
        ("warning", p.base0a),
        ("info", p.base0d),
        ("hint", p.base03),
    ]);
    let syntax = hex_table(&[
        ("comment", p.base03),
        ("variable", p.base08),
        ("property", p.base08),
        ("constant", p.base09),
        ("number", p.base09),
        ("boolean", p.base09),
        ("type", p.base0a),
        ("attribute", p.base0a),
        ("string", p.base0b),
        ("escape", p.base0c),
        ("function", p.base0d),
        ("constructor", p.base0d),
        ("keyword", p.base0e),
        ("label", p.base0e),
        ("operator", p.base05),
        ("punctuation", p.base05),
        ("delimiter", p.base05),
        ("parameter", p.base08),
        ("field", p.base08),
        ("tag", p.base08),
        ("tag.attribute", p.base09),
        ("float", p.base09),
        ("character", p.base0b),
        ("module", p.base0a),
        ("namespace", p.base0a),
        ("method", p.base0d),
        ("conditional", p.base0e),
        ("repeat", p.base0e),
        ("include", p.base0e),
        ("exception", p.base0e),
        ("storageclass", p.base0e),
        ("preproc", p.base0e),
        ("text.title", p.base0d),
        ("text.literal", p.base0b),
        ("text.uri", p.base0c),
        ("text.reference", p.base08),
    ]);
    let accents = hex_table(&[
        ("red", p.base08),
        ("orange", p.base09),
        ("yellow", p.base0a),
        ("green", p.base0b),
        ("cyan", p.base0c),
        ("blue", p.base0d),
        ("purple", p.base0e),
        ("brown", p.base0f),
    ]);
    table.insert("syntax".into(), toml::Value::Table(syntax));
    table.insert("accents".into(), toml::Value::Table(accents));
    table
}

fn to_hex(color: Rgba) -> String {
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        byte(color.r),
        byte(color.g),
        byte(color.b),
        byte(color.a)
    )
}

pub struct ParsedTheme {
    pub theme: Theme,
    pub variant: Option<String>,
}

pub fn parse_theme(source: &str, overrides: &toml::Table) -> Result<ParsedTheme, String> {
    let table: toml::Table = toml::from_str(source).map_err(|e| e.to_string())?;
    let (mut table, variant) = if table.contains_key("palette") {
        let scheme: Base16 = table
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        (base16_table(&scheme.palette), scheme.variant)
    } else {
        (table, None)
    };
    merge(&mut table, overrides.clone());
    let theme: Theme = table
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string())?;
    Ok(ParsedTheme { theme, variant })
}

fn hex<'de, D: Deserializer<'de>>(d: D) -> Result<Rgba, D::Error> {
    parse_hex(&String::deserialize(d)?).map_err(D::Error::custom)
}

fn hex_map<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Rgba>, D::Error> {
    BTreeMap::<String, String>::deserialize(d)?
        .into_iter()
        .map(|(name, value)| Ok((name, parse_hex(&value).map_err(D::Error::custom)?)))
        .collect()
}

fn optional_hex<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Rgba>, D::Error> {
    hex(d).map(Some)
}

fn parse_hex(s: &str) -> Result<Rgba, String> {
    let digits = s.strip_prefix('#').unwrap_or(s);
    let invalid = || format!("invalid colour {s:?}, expected \"#rrggbb\" or \"#rrggbbaa\"");
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid());
    }

    let value = u32::from_str_radix(digits, 16).map_err(|_| invalid())?;
    match digits.len() {
        6 => Ok(rgb(value)),
        8 => Ok(rgba(value)),
        _ => Err(invalid()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rgb_and_rgba() {
        assert_eq!(parse_hex("#151515"), Ok(rgb(0x151515)));
        assert_eq!(parse_hex("#264f78aa"), Ok(rgba(0x264f78aa)));
        assert_eq!(parse_hex("efefef"), Ok(rgb(0xefefef)));
    }

    #[test]
    fn parses_base16_schemes() {
        let source = include_str!("../assets/themes/base16/ocean.toml");
        let parsed = parse_theme(source, &toml::Table::new()).unwrap();
        assert_eq!(parsed.variant.as_deref(), Some("dark"));
        assert_eq!(parsed.theme.editor_bg, rgb(0x2b303b));
        assert_eq!(parsed.theme.text, rgb(0xc0c5ce));
        assert_eq!(parsed.theme.find_match.a, 0x40 as f32 / 255.);
        assert_eq!(parsed.theme.cursor_glow, Some(rgb(0x8fa1b3)));
        assert_eq!(
            parsed.theme.syntax_color("function.method"),
            Some(rgb(0x8fa1b3))
        );
        assert_eq!(parsed.theme.syntax_color("string"), Some(rgb(0xa3be8c)));
        assert_eq!(parsed.theme.syntax_color("nonexistent.thing"), None);
        assert_eq!(parsed.theme.accent(Some("brown")), Some(rgb(0xab7967)));
        assert_eq!(parsed.theme.accent(Some("nope")), None);
        assert_eq!(parsed.theme.accent(None), None);
    }

    #[test]
    fn parses_syntax_table() {
        let source = include_str!("../assets/themes/woofitor-dark.toml");
        let theme = parse_theme(source, &toml::Table::new()).unwrap().theme;
        assert!(theme.syntax_color("keyword").is_some());
        assert!(theme.syntax_color("comment.documentation").is_some());
    }

    #[test]
    fn reports_missing_base16_colours() {
        let err = parse_theme("[palette]\nbase00 = \"#000000\"", &toml::Table::new())
            .err()
            .unwrap();
        assert!(err.contains("base01"), "{err}");
    }

    #[test]
    fn overrides_apply_to_both_theme_formats() {
        let overrides: toml::Table =
            toml::from_str("cursor = \"#ff0000\"\n[syntax]\nkeyword = \"#00ff00\"").unwrap();
        for source in [
            include_str!("../assets/themes/woofitor-dark.toml"),
            include_str!("../assets/themes/base16/ocean.toml"),
        ] {
            let theme = parse_theme(source, &overrides).unwrap().theme;
            assert_eq!(theme.cursor, rgb(0xff0000));
            assert_eq!(theme.syntax_color("keyword"), Some(rgb(0x00ff00)));
            assert!(theme.syntax_color("string").is_some());
        }
    }

    #[test]
    fn rejects_unknown_override() {
        let overrides: toml::Table = toml::from_str("cursr = \"#ff0000\"").unwrap();
        let source = include_str!("../assets/themes/woofitor-dark.toml");
        let err = parse_theme(source, &overrides).err().unwrap();
        assert!(err.contains("cursr"), "{err}");
    }

    #[test]
    fn hex_round_trips() {
        for value in [0x2b303bff_u32, 0x264f78aa, 0x00000000, 0xffffffff] {
            assert_eq!(parse_hex(&to_hex(rgba(value))), Ok(rgba(value)));
        }
    }

    #[test]
    fn rejects_bad_colours() {
        for bad in ["", "#fff", "#12345", "#gggggg", "#+12345", "#1234567"] {
            assert!(parse_hex(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
