//! The palette of the surface skin: the same tokens `rang theme --json` gives the foot-hosted
//! skin (D08.7, D08.10). Nothing here invents a colour.
use std::path::Path;
use std::process::{Command, Stdio};

pub type Rgb = (u8, u8, u8);

#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub theme: String,
    pub scale: f32,
    pub high_contrast: bool,
    pub gradient: bool,
    pub motion_ms: u32,
    pub background: Rgb,
    pub foreground: Rgb,
    pub accent: Rgb,
    pub card: Rgb,
    pub selected: Rgb,
    pub hairline: Rgb,
    pub muted: Rgb,
    pub fin_middle: Rgb,
    pub fin_end: Rgb,
}

impl Default for Palette {
    /// os-dark, as in `cli/data/theme.palette` (the fallback when `rang` is not installed).
    fn default() -> Palette {
        let hex = |s: &str| hex(s).unwrap_or((0, 0, 0));
        Palette {
            theme: "os-dark".into(),
            scale: 1.0,
            high_contrast: false,
            gradient: true,
            motion_ms: 120,
            background: hex("#14161b"),
            foreground: hex("#d8dee9"),
            accent: hex("#6fb1ff"),
            card: hex("#1b1e25"),
            selected: hex("#252a35"),
            hairline: hex("#39404e"),
            muted: hex("#a9b4c6"),
            fin_middle: hex("#b3a4ff"),
            fin_end: hex("#f08bd8"),
        }
    }
}

pub fn hex(s: &str) -> Option<Rgb> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok();
    Some((byte(0)?, byte(1)?, byte(2)?))
}

/// Reads the configured palette from `rang theme --json`; falls back to os-dark when `rang`
/// cannot be asked (`theme` is not installed in a minimal test environment).
pub fn configured() -> Palette {
    let out = Command::new("/usr/bin/rang").args(["theme", "--json"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    match out {
        Ok(o) if o.status.success() => parse(&String::from_utf8_lossy(&o.stdout)).unwrap_or_default(),
        _ => Palette::default(),
    }
}

/// Parses one JSON object from `rang theme --json`: fixed ASCII keys and six-digit hex values.
pub fn parse(json: &str) -> Option<Palette> {
    let mut p = Palette::default();
    let field = |key: &str| -> Option<String> {
        let needle = format!("\"{key}\":");
        let at = json.find(&needle)? + needle.len();
        let rest = json[at..].trim_start();
        if let Some(rest) = rest.strip_prefix('"') {
            let end = rest.find('"')?;
            Some(rest[..end].to_string())
        } else {
            let end = rest.find([',', '}', ' ', '\n']).unwrap_or(rest.len());
            Some(rest[..end].to_string())
        }
    };
    p.theme = field("theme")?;
    p.scale = field("scale")?.parse().ok()?;
    p.high_contrast = field("high_contrast")? == "true";
    p.gradient = field("gradient")? == "true";
    p.motion_ms = field("motion_ms")?.parse().ok()?;
    let inside = json.find("\"palette\":{")? + "\"palette\":{".len();
    let palette = &json[inside..];
    let token = |name: &str, at: &mut Rgb| {
        if let Some(value) = field_in(palette, name) {
            if let Some(rgb) = hex(&value) {
                *at = rgb;
            }
        }
    };
    token("background", &mut p.background);
    token("foreground", &mut p.foreground);
    token("accent", &mut p.accent);
    token("card", &mut p.card);
    token("selected", &mut p.selected);
    token("hairline", &mut p.hairline);
    token("muted", &mut p.muted);
    token("fin_middle", &mut p.fin_middle);
    token("fin_end", &mut p.fin_end);
    // High contrast: opaque card, foreground hairlines and a solid fin (D08.10, "Motion").
    if p.high_contrast {
        p.hairline = p.foreground;
        p.fin_middle = p.accent;
        p.fin_end = p.accent;
    }
    Some(p)
}

fn field_in(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// The desktop's font directory, in the image at this path; in a test environment it can be
/// named by `RANG_FONT_DIR`.
pub fn font_dir() -> std::path::PathBuf {
    std::env::var_os("RANG_FONT_DIR").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| {
        let _ = Path::new("/usr/share/fonts/dejavu");
        std::path::PathBuf::from("/usr/share/fonts/dejavu")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_policy_from_rang_theme() {
        let json = r##"{"theme":"os-light","scale":1.5,"high_contrast":false,"gradient":true,"motion_ms":120,"palette":{"background":"#f6f7f9","foreground":"#14161b","accent":"#0b4a94","card":"#ffffff","selected":"#e6ecf7","hairline":"#8a94a6","muted":"#3d4656","fin_middle":"#4a35b5","fin_end":"#8f1f7c"}}}"##;
        let p = parse(json).unwrap();
        assert_eq!(p.theme, "os-light");
        assert_eq!(p.card, (255, 255, 255));
        assert_eq!(p.scale, 1.5);
        assert_eq!(p.motion_ms, 120);
        assert!(p.gradient);
        let high = json.replace("\"high_contrast\":false", "\"high_contrast\":true").replace("\"gradient\":true", "\"gradient\":false");
        let p = parse(&high).unwrap();
        assert!(p.high_contrast && !p.gradient);
        assert_eq!(p.hairline, p.foreground);
        assert_eq!(p.fin_end, p.accent);
        assert_eq!(parse("not json"), None);
    }
}
