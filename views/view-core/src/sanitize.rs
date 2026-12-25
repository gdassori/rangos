//! Output sanitising (D07.2): everything a command prints is untrusted. Renderers pass
//! every string through here before drawing it, so that data (a Wi-Fi SSID, a file name)
//! cannot move the cursor, change the terminal title or reorder the text on screen.
//! Values substituted into an argv are never sanitised: they stay the data as it was read.

/// Decode command output: invalid UTF-8 becomes U+FFFD.
pub fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Display-safe text that may span lines: `\n` is kept, a tab becomes 4 spaces, every other
/// C0 control (ESC included, so no escape sequence survives) and DEL become `^X`, C1
/// controls and the bidi overrides (U+202A-202E, U+2066-2069) become U+FFFD.
pub fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => out.push('\n'),
            '\t' => out.push_str("    "),
            '\0'..='\x1f' => {
                out.push('^');
                out.push((c as u8 + 0x40) as char);
            }
            '\x7f' => out.push_str("^?"),
            '\u{80}'..='\u{9f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

/// Display-safe text for one screen line: as `text`, and a newline becomes `^J`.
pub fn line(s: &str) -> String {
    text(s).replace('\n', "^J")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_sequences_are_defused() {
        // OSC 0 (set the title), CSI (move the cursor, clear), a bare BEL.
        assert_eq!(line("\x1b]0;x\x07"), "^[]0;x^G");
        assert_eq!(line("a\x1b[2J\x1b[Hb"), "a^[[2J^[[Hb");
        assert_eq!(line("\r\x08\x7f\0"), "^M^H^?^@");
    }

    #[test]
    fn c1_and_bidi_become_the_replacement_glyph() {
        // U+009B is the one-character CSI, U+009D the one-character OSC.
        assert_eq!(line("\u{9b}2J\u{9d}0;x\u{9c}"), "\u{fffd}2J\u{fffd}0;x\u{fffd}");
        assert_eq!(line("a\u{202e}b\u{2066}c\u{2069}\u{202a}"), "a\u{fffd}b\u{fffd}c\u{fffd}\u{fffd}");
    }

    #[test]
    fn tabs_newlines_and_plain_unicode() {
        assert_eq!(text("a\tb\nc"), "a    b\nc");
        assert_eq!(line("a\tb\nc"), "a    b^Jc");
        assert_eq!(line("caffè 日本 ✓ \u{e9}"), "caffè 日本 ✓ \u{e9}");
    }

    #[test]
    fn invalid_utf8_is_lossy_and_no_control_survives() {
        assert_eq!(decode(b"a\xffb"), "a\u{fffd}b");
        let all: String = (0u32..0x3000).filter_map(char::from_u32).collect();
        let bad = |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        assert!(!line(&all).chars().any(bad));
        assert!(!text(&all).chars().any(|c| c != '\n' && bad(c)));
    }
}
