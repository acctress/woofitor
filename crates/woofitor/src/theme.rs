use gpui::{Rgba, rgb, rgba};
use serde::{Deserialize, Deserializer, de::Error};

#[derive(Clone, Deserialize)]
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
    base04: Rgba,
    #[serde(deserialize_with = "hex")]
    base05: Rgba,
    #[serde(rename = "base0A", alias = "base0a", deserialize_with = "hex")]
    base0a: Rgba,
    #[serde(rename = "base0D", alias = "base0d", deserialize_with = "hex")]
    base0d: Rgba,
}

impl From<&Base16Palette> for Theme {
    fn from(p: &Base16Palette) -> Self {
        let tint = |color: Rgba, alpha: f32| Rgba { a: alpha, ..color };
        Theme {
            text: p.base05,
            text_muted: p.base04,
            editor_bg: p.base00,
            cursor_line_bg: p.base01,
            cursor: p.base05,
            cursor_glow: Some(p.base0d),
            selection: p.base02,
            panel_bg: p.base01,
            border: p.base02,
            hover_bg: p.base02,
            find_match: tint(p.base0a, 0.25),
            find_match_active: tint(p.base0a, 0.6),
        }
    }
}

pub struct ParsedTheme {
    pub theme: Theme,
    pub variant: Option<String>,
}

pub fn parse_theme(source: &str) -> Result<ParsedTheme, String> {
    let table: toml::Table = toml::from_str(source).map_err(|e| e.to_string())?;
    if table.contains_key("palette") {
        let scheme: Base16 = table
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        Ok(ParsedTheme {
            theme: Theme::from(&scheme.palette),
            variant: scheme.variant,
        })
    } else {
        let theme: Theme = table
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        Ok(ParsedTheme {
            theme,
            variant: None,
        })
    }
}

fn hex<'de, D: Deserializer<'de>>(d: D) -> Result<Rgba, D::Error> {
    parse_hex(&String::deserialize(d)?).map_err(D::Error::custom)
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
        let parsed = parse_theme(source).unwrap();
        assert_eq!(parsed.variant.as_deref(), Some("dark"));
        assert_eq!(parsed.theme.editor_bg, rgb(0x2b303b));
        assert_eq!(parsed.theme.text, rgb(0xc0c5ce));
        assert_eq!(parsed.theme.find_match.a, 0.25);
        assert_eq!(parsed.theme.cursor_glow, Some(rgb(0x8fa1b3)));
    }

    #[test]
    fn reports_missing_base16_colours() {
        let err = parse_theme("[palette]\nbase00 = \"#000000\"")
            .err()
            .unwrap();
        assert!(err.contains("base01"), "{err}");
    }

    #[test]
    fn rejects_bad_colours() {
        for bad in ["", "#fff", "#12345", "#gggggg", "#+12345", "#1234567"] {
            assert!(parse_hex(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
