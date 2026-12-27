//! The look the terminal programs share (D08.10): the styles, the thin frame, the mark of
//! what has the keyboard, the mark in front of a word that names a state.
//!
//! Two rules hold for every style here:
//! - text is never told apart by a colour alone, and never drawn in a colour of its own:
//!   whose palette the terminal has is not known (it may be a light one), and the text has
//!   to be readable on it. A colour is only on cells that are not text (a mark, a line of a
//!   chart), and beside it there is a word or another shape;
//! - on the text console `dim` and `reversed with bold` are both the dark grey of entry 8
//!   (2.8:1 on black, 3.2:1 on the grey of a reversed cell): no text is drawn with them.
use crate::{bold, dim, put, rev, width};
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};

/// The mark of what has the keyboard, and of a state: U+2588, which the kernel's console
/// font and both fonts of D03.7 have (measured by T08.12; U+258C is in neither).
pub const MARK: &str = "\u{2588}";
/// The mark of a state that is as it should be: small, for there are many of them.
pub const DOT: &str = "\u{b7}";
/// The box-drawing glyphs every console font has (T08.12). `GLYPHS` is all there is: a
/// program that needs another shape does without it.
pub const HLINE: &str = "\u{2500}";
pub const VLINE: &str = "\u{2502}";
pub const TOP: (&str, &str) = ("\u{250c}", "\u{2510}");
pub const TEE: (&str, &str) = ("\u{251c}", "\u{2524}");
pub const BOTTOM: (&str, &str) = ("\u{2514}", "\u{2518}");
/// The characters outside ASCII that a program may draw by itself.
pub const GLYPHS: &str = "\u{250c}\u{2500}\u{2510}\u{2502}\u{251c}\u{2524}\u{2514}\u{2518}\u{b7}\u{2588}";

/// The styles. The accent and the three colours of a state are for cells that are not text.
#[derive(Debug, Clone)]
pub struct Theme {
    /// The lines of a frame.
    pub line: Style,
    pub text: Style,
    /// Text that is read second: a description, the keys, a column's name.
    pub muted: Style,
    /// Text that cannot be used now.
    pub inactive: Style,
    pub matched: Style,
    /// The selected row, and a pressed-down button: every text of it in one style (D08.10,
    /// "Contrast"); the matched letters are marked by underline, not by colour.
    pub selected: Style,
    pub selected_matched: Style,
    pub accent: Style,
    /// What asks to be read first: a title, a question, the result of an action.
    pub note: Style,
    pub good: Style,
    pub warn: Style,
    pub bad: Style,
}

impl Default for Theme {
    /// The styles of a terminal that is not the text console, with colours.
    fn default() -> Theme {
        Theme::new(false, true)
    }
}

impl Theme {
    /// `console`: the terminal is the kernel's text console. `colour`: colours are wanted.
    pub fn new(console: bool, colour: bool) -> Theme {
        // Bold is part of a colour here: the console makes a bright colour of a dark one by
        // setting its `bold`, and does not take that back with the colour. So it is asked
        // for, and taken back by whoever draws the next cell.
        let mark = |c: Color| if colour { bold().fg(c) } else { bold() };
        Theme {
            line: dim(),
            text: Style::new(),
            muted: if console { Style::new() } else { dim() },
            inactive: dim(),
            matched: bold(),
            selected: rev(),
            selected_matched: rev().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            accent: mark(Color::LightBlue),
            note: bold(),
            good: mark(Color::LightGreen),
            warn: mark(Color::LightYellow),
            bad: mark(Color::LightRed),
        }
    }

    /// The styles for the terminal this program runs in: `TERM`, and `NO_COLOR` (no colour
    /// when it is set and not empty).
    pub fn of_terminal() -> Theme {
        let var = |name| std::env::var_os(name).unwrap_or_default();
        Theme::new(var("TERM") == "linux", var("NO_COLOR").is_empty())
    }
}

/// `s` in at most `max` cells: cut with `...` when it is longer.
pub fn fit(s: &str, max: u16) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    for c in s.chars() {
        let mut next = out.clone();
        next.push(c);
        if width(&next) + 3 > max {
            break;
        }
        out = next;
    }
    if max >= 3 {
        out.push_str("...");
    }
    out
}

/// A frame of thin lines, `w` columns wide from `x`.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub x: u16,
    pub w: u16,
}

impl Frame {
    /// A horizontal line of the frame, with its two ends (`TOP`, `TEE`, `BOTTOM`).
    pub fn rule(&self, buf: &mut Buffer, y: u16, ends: (&str, &str), style: Style) {
        put(buf, self.x, y, 1, ends.0, style);
        line(buf, self.x + 1, y, self.w.saturating_sub(2), style);
        put(buf, self.x + self.w - 1, y, 1, ends.1, style);
    }

    /// The two sides of a line of the frame, drawn last: nothing of the line is on them.
    pub fn sides(&self, buf: &mut Buffer, y: u16, style: Style) {
        put(buf, self.x, y, 1, VLINE, style);
        put(buf, self.x + self.w - 1, y, 1, VLINE, style);
    }
}

/// `w` cells of a horizontal line.
pub fn line(buf: &mut Buffer, x: u16, y: u16, w: u16, style: Style) {
    for x in x..x.saturating_add(w) {
        put(buf, x, y, 1, HLINE, style);
    }
}

/// What a word says of the thing it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// It works.
    Good,
    /// It does not run, and nothing is wrong with that.
    Off,
    /// It is on its way, or needs a look.
    Warn,
    /// It has failed.
    Bad,
}

impl Tone {
    /// The mark in front of the word, its style, and the style of the word. What is as it
    /// should be is quiet, what needs a look is not: of thirty services the one that has
    /// crashed is seen first.
    pub fn look(self, t: &Theme) -> (&'static str, Style, Style) {
        match self {
            Tone::Good => (DOT, t.good, t.text),
            Tone::Off => (" ", t.text, t.muted),
            Tone::Warn => (MARK, t.warn, t.text),
            Tone::Bad => (MARK, t.bad, t.note),
        }
    }
}

const WORDS: &[(Tone, &[&str])] = &[
    (Tone::Good, &["started", "running", "active", "online", "connected", "mounted", "enabled", "up"]),
    (Tone::Off, &["stopped", "inactive", "offline", "disconnected", "unmounted", "disabled", "down"]),
    (Tone::Warn, &["starting", "stopping", "scheduled", "degraded", "paused", "pending", "unknown"]),
    (Tone::Bad, &["crashed", "failed", "error", "dead", "unreachable"]),
];

/// The state a whole text names, with the words to show for it: `started`, and
/// `[  started  ]` as the service manager prints it (`[ started 02:11:09 (0) ]` for a
/// supervised one), without the brackets. `None` for any other text: a sentence that has
/// one of the words in it is not a state.
pub fn state(text: &str) -> Option<(Tone, &str)> {
    let whole = text.trim();
    let inner = whole.strip_prefix('[').and_then(|s| s.strip_suffix(']')).map(str::trim);
    let word = match inner {
        Some(s) => s.split_whitespace().next()?,
        None => whole,
    };
    let tone = WORDS.iter().find(|(_, ws)| ws.iter().any(|w| w.eq_ignore_ascii_case(word)))?.0;
    Some((tone, inner.unwrap_or(whole)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    type Rgb = (u8, u8, u8);

    fn luminance((r, g, b): Rgb) -> f64 {
        let f = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
    }
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The kernel's own sixteen colours, which the text console has until a theme sets it.
    const VGA: [Rgb; 16] = [
        (0, 0, 0), (170, 0, 0), (0, 170, 0), (170, 85, 0), (0, 0, 170), (170, 0, 170), (0, 170, 170), (170, 170, 170),
        (85, 85, 85), (255, 85, 85), (85, 255, 85), (255, 255, 85), (85, 85, 255), (255, 85, 255), (85, 255, 255), (255, 255, 255),
    ];

    fn entry(c: Option<Color>) -> usize {
        match c {
            None => 7,
            Some(Color::LightBlue) => 12,
            Some(Color::LightGreen) => 10,
            Some(Color::LightYellow) => 11,
            Some(Color::LightRed) => 9,
            other => panic!("a colour this test does not know: {other:?}"),
        }
    }

    /// The two colours of a cell on the text console, as the kernel's build_attr
    /// (drivers/tty/vt/vt.c) makes them of the attributes.
    fn on_console(s: Style) -> (Rgb, Rgb) {
        let has = |m| s.add_modifier.contains(m);
        // A bright colour is asked for with its own number: entry 8 and up.
        let mut a = entry(s.fg);
        if has(Modifier::UNDERLINED) {
            a = 15;
        } else if has(Modifier::DIM) {
            a = 8;
        }
        if has(Modifier::REVERSED) {
            a = (a & 0x88) | (((a >> 4) | (a << 4)) & 0x77);
        }
        if has(Modifier::BOLD) && s.fg.is_none() {
            a ^= 8;
        }
        (VGA[a & 15], VGA[a >> 4])
    }

    /// The dark palette of D08.7 and D08.10 in the graphical terminal. `dim` is its muted
    /// text there: the terminal's `dim7` is set to it.
    fn on_dark(s: Style) -> (Rgb, Rgb) {
        let (ground, text, muted) = ((0x14, 0x16, 0x1b), (0xd8, 0xde, 0xe9), (0xa9, 0xb4, 0xc6));
        let fg = match s.fg {
            Some(Color::LightBlue) => (0x6f, 0xb1, 0xff),
            Some(Color::LightGreen) => (0x8f, 0xd1, 0x9e),
            Some(Color::LightYellow) => (0xf2, 0xc9, 0x4c),
            Some(Color::LightRed) => (0xff, 0x6b, 0x6b),
            None if s.add_modifier.contains(Modifier::DIM) => muted,
            None => text,
            other => panic!("a colour this test does not know: {other:?}"),
        };
        if s.add_modifier.contains(Modifier::REVERSED) { (ground, fg) } else { (fg, ground) }
    }

    #[test]
    fn text_has_7_to_1_and_a_mark_3_to_1_on_the_console_and_in_the_dark_palette() {
        for colour in [true, false] {
            for (place, t) in [("console", Theme::new(true, colour)), ("dark", Theme::new(false, colour))] {
                let measure = |s: Style| {
                    let (a, b) = if place == "console" { on_console(s) } else { on_dark(s) };
                    contrast(a, b)
                };
                for (name, s) in [
                    ("text", t.text), ("muted", t.muted), ("matched", t.matched), ("selected", t.selected),
                    ("selected_matched", t.selected_matched), ("note", t.note),
                ] {
                    assert!(s.fg.is_none(), "{name} is text and has a colour of its own");
                    assert!(measure(s) >= 7.0, "{place}, {name}: {:.2}:1", measure(s));
                }
                for (name, s) in [("accent", t.accent), ("good", t.good), ("warn", t.warn), ("bad", t.bad)] {
                    assert!(measure(s) >= 3.0, "{place}, {name}: {:.2}:1", measure(s));
                    assert_eq!(s.fg.is_some(), colour, "{name}: NO_COLOR");
                }
            }
        }
        // What the rules at the top of this file avoid, measured.
        assert!(measure_pair(on_console(dim())) < 3.0);
        assert!(measure_pair(on_console(rev().add_modifier(Modifier::BOLD))) < 4.0);
    }

    fn measure_pair((a, b): (Rgb, Rgb)) -> f64 {
        contrast(a, b)
    }

    #[test]
    fn a_state_is_a_whole_word_with_or_without_the_brackets_of_the_service_manager() {
        for (text, want) in [
            ("started", Some((Tone::Good, "started"))),
            (" [  started  ]", Some((Tone::Good, "started"))),
            ("[ stopped ]", Some((Tone::Off, "stopped"))),
            ("[  inactive]", Some((Tone::Off, "inactive"))),
            ("[ starting ]", Some((Tone::Warn, "starting"))),
            ("[ crashed ]", Some((Tone::Bad, "crashed"))),
            ("[ started 02:11:09 (0) ]", Some((Tone::Good, "started 02:11:09 (0)"))),
            ("DOWN", Some((Tone::Off, "DOWN"))),
            ("Failed", Some((Tone::Bad, "Failed"))),
            ("it has failed", None),
            ("started: no", None),
            ("[x]", None),
            ("[started", None),
            ("[]", None),
            ("", None),
            ("7", None),
        ] {
            assert_eq!(state(text), want, "{text:?}");
        }
        // Without a colour the word says it, and the full mark is only in front of what
        // needs a look.
        let t = Theme::new(false, false);
        let marks = [Tone::Good, Tone::Off, Tone::Warn, Tone::Bad].map(|tone| tone.look(&t).0);
        assert_eq!(marks, [DOT, " ", MARK, MARK]);
    }

    #[test]
    fn fit_cuts_with_dots() {
        assert_eq!(fit("abcdef", 6), "abcdef");
        assert_eq!(fit("abcdefg", 6), "abc...");
        assert_eq!(fit("abcdefg", 2), "");
    }

    #[test]
    fn a_frame_is_drawn_from_the_glyphs_every_console_font_has() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 4));
        let f = Frame { x: 1, w: 6 };
        f.rule(&mut buf, 0, TOP, Style::new());
        f.sides(&mut buf, 1, Style::new());
        f.rule(&mut buf, 2, TEE, Style::new());
        f.rule(&mut buf, 3, BOTTOM, Style::new());
        let rows: Vec<String> = (0..4).map(|y| (0..8).map(|x| buf[(x, y)].symbol()).collect()).collect();
        assert_eq!(rows, [" ┌────┐ ", " │    │ ", " ├────┤ ", " └────┘ "]);
        assert!(rows.concat().chars().all(|c| c == ' ' || GLYPHS.contains(c)));
        assert!(GLYPHS.contains(MARK) && GLYPHS.contains(DOT) && GLYPHS.chars().count() == 10);
    }
}
