//! A terminal screen captured with its escape sequences (tmux capture-pane -e) as HTML for a
//! <pre>: colours and bold, dim, italic, underline, reverse become spans, every other escape
//! sequence is dropped.

use crate::text::esc;

#[derive(Clone, PartialEq)]
enum Colour {
    /// One of the 16 colours (8 for a background) that have a class in style.css.
    Named(u32),
    Rgb(u32, u32, u32),
}

#[derive(Clone, Default, PartialEq)]
struct Style {
    /// Bold, dim, italic, underline, reverse.
    flags: [bool; 5],
    fg: Option<Colour>,
    bg: Option<Colour>,
}

/// The pieces of a capture: text, or the parameters of a change of style (`ESC [ ... m`).
enum Piece<'a> {
    Text(&'a str),
    Style(&'a str),
}

/// The length of the escape sequence or control character at the start of `s` (0: there is
/// none) and, for a change of style, its parameters.
fn control(s: &str) -> (usize, Option<&str>) {
    let b = s.as_bytes();
    match b[0] {
        0x1b => {}
        0..=8 | 0x0b..=0x1f | 0x7f => return (1, None),
        _ => return (0, None),
    }
    if b.get(1) == Some(&b'[') {
        let run = |from: usize, f: fn(&u8) -> bool| from + b[from..].iter().take_while(|c| f(c)).count();
        let params = run(2, |c| matches!(c, b'0'..=b'9' | b';' | b'?'));
        let end = run(params, |c| matches!(c, b' '..=b'/'));
        if matches!(b.get(end), Some(b'@'..=b'~')) {
            return (end + 1, (b[end] == b'm').then(|| &s[2..params]));
        }
    }
    if b.get(1) == Some(&b']') {
        let end = 2 + b[2..].iter().take_while(|c| !matches!(c, 7 | 0x1b)).count();
        match (b.get(end), b.get(end + 1)) {
            (Some(7), _) => return (end + 1, None),
            (Some(0x1b), Some(b'\\')) => return (end + 2, None),
            _ => {}
        }
    }
    (if matches!(b.get(1), Some(b'@'..=b'_')) { 2 } else { 1 }, None)
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < text.len() {
        let (len, style) = control(&text[at..]);
        if len == 0 {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        if start < at {
            out.push(Piece::Text(&text[start..at]));
        }
        out.extend(style.map(Piece::Style));
        at += len;
        start = at;
    }
    if start < at {
        out.push(Piece::Text(&text[start..]));
    }
    out
}

/// The text of a capture without its escape sequences.
pub fn strip(text: &str) -> String {
    let text = text.replace('\r', "");
    pieces(&text).iter().map(|p| if let Piece::Text(t) = p { t } else { "" }).collect()
}

/// A colour of the 256-colour palette; the first `named` have a class.
fn palette(n: u32, named: u32) -> Colour {
    if n < named {
        return Colour::Named(n);
    }
    let n = n.clamp(16, 255);
    if n >= 232 {
        let v = 8 + 10 * (n - 232);
        return Colour::Rgb(v, v, v);
    }
    let level = |i: u32| [0, 95, 135, 175, 215, 255][(i % 6) as usize];
    Colour::Rgb(level((n - 16) / 36), level((n - 16) / 6), level(n - 16))
}

fn apply(style: &mut Style, params: &str) {
    let codes: Vec<u32> = params.split(';').map(|p| p.parse().unwrap_or(0)).collect();
    let mut i = 0;
    while i < codes.len() {
        match codes[i] {
            0 => *style = Style::default(),
            c @ 1..=4 => style.flags[c as usize - 1] = true,
            7 => style.flags[4] = true,
            22 => style.flags[..2].fill(false),
            c @ 23..=24 => style.flags[c as usize - 21] = false,
            27 => style.flags[4] = false,
            c @ 30..=37 => style.fg = Some(Colour::Named(c - 30)),
            c @ 90..=97 => style.fg = Some(Colour::Named(c - 82)),
            39 => style.fg = None,
            c @ 40..=47 => style.bg = Some(Colour::Named(c - 40)),
            c @ 100..=107 => style.bg = Some(Colour::Named(c - 100)),
            49 => style.bg = None,
            c @ (38 | 48) => {
                let (colour, used) = match codes[i + 1..] {
                    [5, n, ..] => (Some(palette(n, if c == 38 { 16 } else { 8 })), 2),
                    [2, r, g, b, ..] => (Some(Colour::Rgb(r.min(255), g.min(255), b.min(255))), 4),
                    _ => (None, 0),
                };
                if colour.is_some() {
                    *(if c == 38 { &mut style.fg } else { &mut style.bg }) = colour;
                }
                i += used;
            }
            _ => {}
        }
        i += 1;
    }
}

fn span(style: &Style) -> String {
    let mut classes: Vec<String> =
        ["b", "d", "i", "u", "rv"].iter().zip(style.flags).filter(|(_, on)| *on).map(|(c, _)| c.to_string()).collect();
    let mut styles = Vec::new();
    for (colour, prefix, property) in [(&style.fg, "f", "color"), (&style.bg, "g", "background")] {
        match colour {
            Some(Colour::Named(n)) => classes.push(format!("{prefix}{n}")),
            Some(Colour::Rgb(r, g, b)) => styles.push(format!("{property}:#{r:02x}{g:02x}{b:02x}")),
            None => {}
        }
    }
    let mut out = String::from("<span");
    if !classes.is_empty() {
        out += &format!(r#" class="{}""#, classes.join(" "));
    }
    if !styles.is_empty() {
        out += &format!(r#" style="{}""#, styles.join(";"));
    }
    out + ">"
}

/// The screen as HTML, without the blank lines at its end.
pub fn to_html(text: &str) -> String {
    let text = text.replace('\r', "");
    let mut style = Style::default();
    let mut out = String::new();
    for piece in pieces(text.trim_end_matches(['\n', ' '])) {
        match piece {
            Piece::Style(params) => apply(&mut style, params),
            Piece::Text(t) if style == Style::default() => out += &esc(t),
            Piece::Text(t) => out += &format!("{}{}</span>", span(&style), esc(t)),
        }
    }
    out
}
